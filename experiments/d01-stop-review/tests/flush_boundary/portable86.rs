//! Export 85 once. Neither the row index nor a realized signature
//! participates in lookup. Each objective has its own table.
use super::*;
use std::collections::BTreeMap;
type Observed = ([i32; 5], usize, usize, usize);
type Rule = [usize; 3];
type Table = BTreeMap<Observed, Rule>;
fn key(i: Input) -> Observed {
    (i.ticks, i.target, i.lost, i.visible)
}
fn name(b: usize) -> &'static str {
    match b {
        8 => "H",
        16 => "T",
        32 => "N",
        _ => unreachable!(),
    }
}
fn format_rule(i: Input, [q, no, yes]: Rule) -> String {
    let [h, t, n, a, b] = i.ticks;
    format!(
        "{h},{t},{n},{a},{b},{},{},{},{},{},{},{},{}",
        i.target + 1,
        i.lost,
        i.visible,
        name(q),
        name(no),
        name(yes),
        name(56 ^ q ^ no),
        name(56 ^ q ^ yes)
    )
}
fn parse(lines: &[String]) -> Option<Table> {
    let mut out = Table::new();
    for line in lines {
        let f: Vec<_> = line.split(',').collect();
        if f.len() != 13 {
            return None;
        }
        let num = |j: usize| f[j].parse::<i32>().ok();
        let ticks = [num(0)?, num(1)?, num(2)?, num(3)?, num(4)?];
        let bit = |j: usize| BITS.into_iter().find(|&b| name(b) == f[j]);
        let (q, no, yes) = (bit(8)?, bit(9)?, bit(10)?);
        let lost = f[6].parse::<usize>().ok()?;
        let visible = f[7].parse::<usize>().ok()?;
        if f[5] != "1"
            || lost >= 64
            || lost & 56 != 56
            || visible >= 64
            || visible & lost != 0
            || q == no
            || q == yes
            || bit(11)? != 56 ^ q ^ no
            || bit(12)? != 56 ^ q ^ yes
        {
            return None;
        }
        if out
            .insert((ticks, 0, lost, visible), [q, no, yes])
            .is_some()
        {
            return None;
        }
    }
    Some(out)
}
fn run(
    table: &Table,
    i: Input,
    mut ask: impl FnMut(usize) -> Option<bool>,
) -> Option<(u8, Vec<usize>)> {
    if i.cuts != 15 {
        return None;
    }
    let &[first, no, yes] = table.get(&key(i))?;
    let mut state = i;
    let mut path = Vec::new();
    let mut q = first;
    for step in 0..3 {
        if state.lost & q == 0 {
            return None;
        }
        let answer = ask(q)?;
        path.push(q);
        state = after(state, q, answer);
        let rows = state.derive()?;
        match outcome(&rows, 0, 0) {
            a @ (1 | 2) => return Some((a, path)),
            3 => {
                q = if step == 0 {
                    if answer { yes } else { no }
                } else {
                    56 ^ first ^ q
                }
            }
            _ => return None,
        }
    }
    None
}

pub(super) fn verify(g: &Protect, groups: &[Group]) {
    for objective in 0..2 {
        let mut records = vec![];
        let mut reference = BTreeMap::new();
        let mut saved = BTreeMap::new();
        for line in include_str!("../../fixtures/fixed85.csv").lines().skip(1) {
            let v: Vec<usize> = line.split(',').map(|x| x.parse().unwrap()).collect();
            if v[0] != objective {
                continue;
            }
            let (j, side, option) = (v[2], v[3], v[4]);
            let (input, old, _) = g.0[j];
            let rule = groups[j].rules[side][option];
            let [first, no, yes] = rule;
            let rows = input.derive().unwrap();
            let mut counts = [0usize; 6];
            for &(s, label) in &rows {
                let second = if s & first == 0 { no } else { yes };
                let mut known = 0;
                let mut path = vec![];
                for bit in [first, second, 56 ^ first ^ second] {
                    known |= bit;
                    path.push(bit);
                    counts[BITS.iter().position(|&b| b == bit).unwrap()
                        + 3 * usize::from(old & (1 << s) != 0)] += 1;
                    let a = outcome(&rows, known, s & known);
                    if a != 3 {
                        assert_eq!(a, label);
                        break;
                    }
                }
                assert!(reference.insert((key(input), s), (label, path)).is_none());
            }
            assert_eq!(counts, v[5..]);
            assert!(saved.insert(key(input), (old, counts, side)).is_none());
            records.push(format_rule(input, rule));
        }
        assert_eq!((records.len(), reference.len()), (280, 2530));
        records.sort();
        for line in &records {
            println!("TAB86,{objective},{line}");
        }
        for order in 0..3 {
            let mut lines = records.clone();
            let mut inputs: Vec<_> = g.0.iter().map(|r| r.0).collect();
            if order == 1 {
                lines.reverse();
                inputs.reverse();
            }
            if order == 2 {
                lines.rotate_left(79);
                inputs.rotate_right(113);
            }
            let table = parse(&lines).unwrap();
            let mut total = [0usize; 6];
            let mut fast = 0;
            let mut visits = 0;
            for i in inputs {
                let mut worlds = i.derive().unwrap();
                if order == 1 {
                    worlds.reverse();
                }
                if order == 2 {
                    worlds.rotate_left(1);
                }
                let mut checks = Vec::new();
                for (s, _) in worlds {
                    let result = run(&table, i, |q| Some(s & q != 0)).unwrap();
                    assert_eq!(&result, &reference[&(key(i), s)]);
                    for stop in 0..result.1.len() {
                        let mut asked = 0;
                        assert!(
                            run(&table, i, |q| {
                                asked += 1;
                                (asked != stop + 1).then_some(s & q != 0)
                            })
                            .is_none()
                        );
                        assert_eq!(asked, stop + 1);
                    }
                    checks.push((s, result.1));
                    visits += 1;
                }
                // Old cohort membership is used only for scoring after replay.
                let (old, expected, side) = saved[&key(i)];
                let mut counts = [0usize; 6];
                assert_eq!(checks.iter().map(|v| v.1.len()).max(), Some(3 - side));
                fast += side;
                for (s, path) in checks {
                    for b in path {
                        let idx = BITS.iter().position(|&x| x == b).unwrap()
                            + 3 * usize::from(old & (1 << s) != 0);
                        counts[idx] += 1;
                        total[idx] += 1;
                    }
                }
                assert_eq!(counts, expected);
            }
            assert_eq!(
                (visits, fast, total.iter().sum::<usize>()),
                (2530, [97, 58][objective], 4737)
            );
            let unknown = Input {
                target: 1,
                ..g.0[0].0
            };
            assert!(run(&table, unknown, |_| panic!("unknown key")).is_none());
            lines.push(lines[0].clone());
            assert!(parse(&lines).is_none());
            println!(
                "OK86 obj={objective} order={order} k={fast} candidates={visits} counts={total:?}"
            );
        }
    }
}

#[path = "ranks87.rs"]
mod ranks87;
