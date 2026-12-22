//! One world is a (boundary, concrete order) pair. Never combine edges from
//! distinct assignments. Six bits: memberships F2/N/T, then three comparisons
//! H/T/N against the chosen actual terminal.
use super::*;

fn tags(m: usize, i: usize) -> String {
    let mut v = vec![];
    for (k, event) in ["F2", "N", "T"].iter().enumerate() {
        if m & (1 << k) != 0 {
            v.push(format!("group({event})"));
        }
    }
    for (k, event) in ["H", "T", "N"].iter().enumerate() {
        if m & (8 << k) != 0 {
            v.push(format!("{event}{}", i + 1));
        }
    }
    v.join("+")
}

#[test]
fn surviving_assignments_cannot_share_one_favourable_order() {
    let t = [0, 1, 2, 3, 4];
    let mut c = [candidate(1, t), candidate(2, t), candidate(3, t)];
    assert_eq!(consensus(&c[1..], true)[1], Mixed); // F2 belongs with H
    // Just H before F2 still leaves N unknown in cut 2.
    let mut h = c;
    for x in &mut h {
        x.before[H] |= 1 << F2_END;
    }
    assert_eq!(verdict(h[0], 1), Pass);
    assert_eq!(consensus(&h[..2], true)[1], Mixed);
    // N before F2 plus F2 in H's group leaves BOTH cuts 2 and 3.
    for x in &mut c {
        x.before[N] |= 1 << F2_END;
    }
    assert_eq!(consensus(&c, true)[1], Mixed); // no membership observation
    for x in &c[1..] {
        assert_eq!(verdict(*x, 1), Pass);
    }
    assert_eq!(consensus(&c[1..], true)[1], Pass);
    assert_eq!(consensus(&c[1..], false)[1], Insufficient);
}

fn labels(m: usize, value: usize, i: usize) -> String {
    let mut parts = vec![describe(m & 7, value & 7)];
    for (k, s) in ["H", "T", "N"].iter().enumerate() {
        let bit = 8 << k;
        if m & bit != 0 {
            parts.push(format!(
                "{s}{}F{}",
                if value & bit != 0 { "<" } else { ">" },
                i + 1
            ));
        }
    }
    parts.join("+")
}

pub(super) fn inspect(
    ticks: [i32; 5],
    mask: u8,
    i: usize,
    feasible: &[u128; 4],
    truth: &[(Order, [bool; 2])],
) {
    let mut states = [0u8; 64];
    let mut assignment = [0u8; 64];
    for (k, &possible) in feasible.iter().enumerate() {
        if mask & (1 << k) == 0 {
            continue;
        }
        for (j, &(o, r)) in truth.iter().enumerate() {
            if possible & (1 << j) == 0 {
                continue;
            }
            let sig = side(k) | (signature(o, i) << 3);
            states[sig] |= if r[i] { 1 } else { 2 };
            assignment[sig] |= 1 << k;
        }
    }
    assert!(states.contains(&1) && states.contains(&2) && !states.contains(&3));
    let keys: Vec<_> = (0..64).filter(|&v| states[v] != 0).collect();
    let mut diff = [false; 64];
    for &a in &keys {
        for &b in &keys {
            if states[a] != states[b] {
                diff[a ^ b] = true;
            }
        }
    }
    let mut fixed = vec![];
    let mut min = 7;
    let mut conditional = vec![];
    let mut strict = vec![];
    let mut cond_min = 7;
    let mut no_order = 7;
    let mut timing_only = 7;
    for m in 0usize..64 {
        let mut out = [0u8; 64];
        let mut cuts = [0u8; 64];
        for &v in &keys {
            out[v & m] |= states[v];
            cuts[v & m] |= assignment[v];
        }
        let size = m.count_ones();
        let sufficient = !out.contains(&3);
        assert_eq!(sufficient, (0..64).all(|d| !diff[d] || d & m != 0));
        if sufficient {
            if m & 56 == 0 {
                no_order = no_order.min(size);
            }
            if m & 7 == 0 {
                timing_only = timing_only.min(size);
            }
            if size < min {
                min = size;
                fixed.clear();
            }
            if size == min {
                fixed.push(tags(m, i));
            }
        }
        if m & 7 == 0 || m & 56 == 0 || size > cond_min {
            continue;
        }
        for v in 0..64 {
            if !matches!(out[v], 1 | 2) || cuts[v].count_ones() < 2 {
                continue;
            }
            // Dropping any one answer must leave both outcomes, including
            // the option of leaving membership completely unknown.
            let irreducible = (0..6).filter(|k| m & (1 << k) != 0).all(|k| {
                let fewer = m & !(1 << k);
                keys.iter()
                    .filter(|&&q| q & fewer == v & fewer)
                    .fold(0u8, |a, &q| a | states[q])
                    == 3
            });
            if !irreducible {
                continue;
            }
            // Stronger certificate: for every compatible world, even a
            // different single observation leaves both answers possible.
            if size == 2
                && keys.iter().filter(|&&q| q & m == v).all(|&q| {
                    (0..6).all(|k| {
                        keys.iter()
                            .filter(|&&other| (other ^ q) & (1 << k) == 0)
                            .fold(0u8, |a, &other| a | states[other])
                            == 3
                    })
                })
            {
                strict.push(format!(
                    "{}:{}:{}",
                    labels(m, v, i),
                    if out[v] == 1 { "pass" } else { "gap" },
                    cuts[v]
                ));
            }
            if size < cond_min {
                cond_min = size;
                conditional.clear();
            }
            conditional.push(format!(
                "{}:{}:{}",
                labels(m, v, i),
                if out[v] == 1 { "pass" } else { "gap" },
                cuts[v]
            ));
        }
    }
    assert!(min > 0 && min <= timing_only && timing_only <= 3);
    let fmt = |n: u32| {
        if n == 7 {
            "-".to_string()
        } else {
            n.to_string()
        }
    };
    println!(
        "JOIN61,{},{},{},{},{},{mask},F{},{min},{},{},{},{},{},{}",
        ticks[0],
        ticks[1],
        ticks[2],
        ticks[3],
        ticks[4],
        i + 1,
        fixed.join("|"),
        fmt(no_order),
        timing_only,
        fmt(cond_min),
        conditional.join("|"),
        strict.join("|")
    );
}

#[path = "unavailable.rs"]
mod unavailable;
