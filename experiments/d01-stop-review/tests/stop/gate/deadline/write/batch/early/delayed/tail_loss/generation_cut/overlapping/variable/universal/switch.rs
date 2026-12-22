//! Two writers, three intervals. A bit in a set denotes one possible vector
//! of byte-local last writers. The common frontier and durability evidence
//! must not change between hypotheses. This projection is specific to this fixture.
use super::{intermediate::Evidence3, uncertain::Finding::Covered};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Rule {
    Free,
    Ascending,
    Descending,
}

// Identify the actual transfer covering each byte under the chosen cut mask.
fn nodes(cuts: u8, base: usize) -> [usize; 3] {
    [
        base,
        base + usize::from(cuts & 1),
        base + cuts.count_ones() as usize,
    ]
}

pub(crate) fn possibilities(a: u8, x: u8, rule: Rule) -> u8 {
    assert!(a < 4 && x < 4);
    let left = nodes(a, 0);
    let right = nodes(x, 3);
    let mut set = 0u8;
    for vector in 0..8 {
        let mut adj = [0u8; 6];
        for i in 0..3 {
            let (u, v) = (left[i], right[i]);
            if vector & (1 << i) != 0 {
                adj[u] |= 1 << v;
            } else {
                adj[v] |= 1 << u;
            }
            if i > 0 && right[i - 1] != v {
                let prev = right[i - 1];
                match rule {
                    Rule::Free => {}
                    Rule::Ascending => adj[prev] |= 1 << v,
                    Rule::Descending => adj[v] |= 1 << prev,
                }
            }
        }
        for k in 0..6 {
            for i in 0..6 {
                if adj[i] & (1 << k) != 0 {
                    adj[i] |= adj[k];
                }
            }
        }
        if (0..6).all(|i| adj[i] & (1 << i) == 0) {
            set |= 1 << vector;
        }
    }
    set
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Decision {
    pub checked: u8, // bit per layout; 1001 means endpoints only
    pub gaps: u8,
    pub unknown: u8,
}
impl Decision {
    pub(crate) fn confirmed(&self) -> bool {
        self.gaps == 0 && self.unknown == 0
    }
}

fn subset(s: u8, t: u8) -> bool {
    s & !t == 0
}

pub(crate) fn decide(raw: [Option<u8>; 4], e: Evidence3) -> Decision {
    let mut compatible = 0u8;
    for n in 0..8 {
        if (0..3).all(|i| e.before_x[i].is_none_or(|b| b == (n & (1 << i) != 0))) {
            compatible |= 1 << n;
        }
    }
    let sets = raw.map(|s| s.unwrap_or(0) & compatible);
    let scope = e.parents <= 3
        && e.terminal <= 3
        && e.parents & !e.terminal == 0
        && e.persisted.iter().all(|&v| v <= 3);
    let nested = scope
        && !sets.contains(&0)
        && [1, 2]
            .iter()
            .all(|&i| subset(sets[0], sets[i]) && subset(sets[i], sets[3]));
    let mut result = Decision {
        checked: 0,
        gaps: 0,
        unknown: 0,
    };
    let mut memo = [None; 8];
    for (i, &set) in sets.iter().enumerate() {
        if nested && (i == 1 || i == 2) {
            continue;
        }
        result.checked |= 1 << i;
        if !scope || set == 0 {
            result.unknown |= 1 << i;
            continue;
        }
        for (n, entry) in memo.iter_mut().enumerate() {
            if set & (1 << n) == 0 {
                continue;
            }
            let ok = entry.get_or_insert_with(|| {
                let exact = Evidence3 {
                    before_x: std::array::from_fn(|k| Some(n & (1 << k) != 0)),
                    ..e
                };
                exact.assess(3, 3) == Covered
            });
            if !*ok {
                result.gaps |= 1 << i;
                break;
            }
        }
    }
    result
}

#[test]
fn split_only_address_order_must_not_hide_middle_failure() {
    let e = Evidence3 {
        parents: 3,
        terminal: 3,
        persisted: [2; 3],
        before_x: [Some(true), None, None],
    };
    let sets = [0, 1, 2, 3].map(|x| {
        Some(possibilities(
            0,
            x,
            if x == 3 { Rule::Ascending } else { Rule::Free },
        ))
    });
    let d = decide(sets, e);
    assert!(!d.confirmed());
    assert_eq!(d.checked, 15);
    assert_eq!(d.gaps, 6);
    assert_eq!(d.unknown, 0);
    // Non-inclusion alone is not a counterexample.
    let all = decide(
        sets,
        Evidence3 {
            persisted: [3; 3],
            ..e
        },
    );
    assert!(all.confirmed());
    assert_eq!(all.checked, 15);
}

#[test]
fn compare_members_not_counts_and_never_accept_an_empty_model() {
    let e = Evidence3 {
        parents: 3,
        terminal: 3,
        persisted: [2; 3],
        before_x: [None; 3],
    };
    // 111 means X last at every position. 001 does not.
    let yes = Some(1 << 7);
    let d = decide([yes, Some(1 << 1), yes, yes], e);
    assert_eq!(
        d,
        Decision {
            checked: 15,
            gaps: 2,
            unknown: 0
        }
    );
    for absent in [None, Some(0)] {
        let d = decide([yes, yes, absent, yes], e);
        assert_eq!(
            d,
            Decision {
                checked: 15,
                gaps: 0,
                unknown: 4
            }
        );
    }
    assert_eq!(
        decide([yes; 4], e),
        Decision {
            checked: 9,
            gaps: 0,
            unknown: 0
        }
    );
    assert_eq!(decide([yes; 4], Evidence3 { terminal: 1, ..e }).unknown, 15);
}

#[test]
fn missing_lower_inclusion_also_uses_all_four() {
    let e = Evidence3 {
        parents: 3,
        terminal: 3,
        persisted: [3; 3],
        before_x: [None; 3],
    };
    let d = decide([Some(129), Some(128), Some(129), Some(255)], e);
    assert!(d.confirmed());
    assert_eq!(d.checked, 15);
}
