//! Synthetic identity classification only. A domain is supplied by a
//! trusted, complete mapping, not inferred from two distinct labels.
use super::*;
#[derive(Clone, Copy)]
struct Scope {
    target: u8,
    generation: u64,
    topology: u64,
    // Canonical data owner, hold list, inventory, issuer, revision source.
    // The identifiers are in one namespace, including across roles.
    domains: [Option<u8>; 5],
    exhaustive: bool,
}
fn disjoint(a: Scope, b: Scope, affected: Ticket, candidate: Ticket, current: Option<u64>) -> bool {
    let matches = |s: Scope, k: Ticket| {
        s.target == k.target
            && s.generation == k.generation
            && s.exhaustive
            && current == Some(s.topology)
            && s.domains.iter().all(Option::is_some)
    };
    matches(a, affected)
        && matches(b, candidate)
        && a.target != b.target
        && a.domains.iter().all(|d| !b.domains.contains(d))
}
fn scoped(
    g: Gate<'_>,
    s: Submission,
    affected: Ticket,
    proof: Option<(Scope, Scope)>,
    live: Option<u64>,
) -> Finding {
    let Some(key) = s.original else {
        return Finding::Unknown;
    };
    if g.live
        .lists
        .1
        .iter()
        .any(|r| r.key.target != key.target || r.key.generation != key.generation)
    {
        return Finding::Unknown;
    }
    let isolated = proof.is_some_and(|(a, b)| disjoint(a, b, affected, key, live));
    decide_at_cut(g, s, isolated)
}
#[test]
fn only_independently_bounded_targets_continue() {
    use Finding::*;
    let mut counts = BTreeMap::new();
    for reverse in [false, true] {
        let source = Ticket {
            target: if reverse { 5 } else { 4 },
            ..LIVE
        };
        let other = Ticket {
            target: if reverse { 4 } else { 5 },
            ..LIVE
        };
        let item = |key, revision, number| Item {
            number,
            revision,
            key,
            image: initial(key),
        };
        let request = |k| Ticket { request: 42, ..k };
        let submission = |key| Submission {
            actor: Authority {
                generation: 8,
                grant: Grant {
                    request: key,
                    worker: 1,
                    slot: MAX,
                },
            },
            original: Some(key),
        };
        let a = submission(request(source));
        let b = submission(request(other));
        let old_a = [item(source, 3, 0)];
        let new_a = [item(source, 4, 0), item(request(source), 4, 1)];
        let old_b = [item(other, 3, 0)];
        let ia = Inventory {
            revision: 3,
            expected: vec![source],
        };
        let ia4 = Inventory {
            revision: 4,
            expected: vec![source, request(source)],
        };
        let ib = Inventory {
            revision: 3,
            expected: vec![other],
        };
        let gate = |lists, key| Gate {
            seq: 10,
            updating: None,
            live: Current {
                lists,
                latest: 3,
                birth: Birth {
                    original: key,
                    issuer_serial: 3,
                },
                committed: None,
            },
        };
        let base_a = gate((3, &old_a[..], &ia), request(source));
        let base_b = gate((3, &old_b[..], &ib), request(other));
        let sa = Scope {
            target: source.target,
            generation: source.generation,
            topology: 7,
            domains: [1, 2, 3, 4, 5].map(Some),
            exhaustive: true,
        };
        let sb = Scope {
            target: other.target,
            generation: other.generation,
            topology: 7,
            domains: [6, 7, 8, 9, 10].map(Some),
            exhaustive: true,
        };
        scope_commit140::check(base_b, b, source, sa, sb);
        let mut scenarios = vec![
            ("separate", Some((sa, sb)), Some(7)),
            ("no_mapping", None, Some(7)),
            ("unknown_revision", Some((sa, sb)), None),
            ("revision_changed", Some((sa, sb)), Some(8)),
            (
                "partial_source",
                Some((
                    Scope {
                        exhaustive: false,
                        ..sa
                    },
                    sb,
                )),
                Some(7),
            ),
            (
                "partial_target",
                Some((
                    sa,
                    Scope {
                        exhaustive: false,
                        ..sb
                    },
                )),
                Some(7),
            ),
            (
                "old_binding",
                Some((
                    sa,
                    Scope {
                        generation: sb.generation - 1,
                        ..sb
                    },
                )),
                Some(7),
            ),
            (
                "wrong_source",
                Some((Scope { target: 9, ..sa }, sb)),
                Some(7),
            ),
        ];
        for (j, name) in [
            "alias",
            "hold",
            "inventory",
            "issuer",
            "revision",
            "cross_role",
            "unknown_domain",
        ]
        .into_iter()
        .enumerate()
        {
            let mut changed = sb;
            match j {
                0..=4 => changed.domains[j] = sa.domains[j],
                5 => changed.domains[1] = sa.domains[2],
                _ => changed.domains[3] = None,
            }
            scenarios.push((name, Some((sa, changed)), Some(7)));
        }
        for line in include_str!("../../fixtures/untracked138.csv")
            .lines()
            .skip(1)
        {
            let f: Vec<_> = line.split(',').collect();
            let step = f[1].parse::<usize>().unwrap();
            let mut live_a = base_a;
            for e in f[0].chars().take(step) {
                match e {
                    'L' => live_a.live.lists = (4, &new_a, live_a.live.lists.2),
                    'I' => live_a.live.lists.2 = &ia4,
                    'G' => {
                        live_a.live.latest = 4;
                        live_a.live.birth.issuer_serial = 4;
                    }
                    _ => unreachable!(),
                }
            }
            let blocked = scoped(live_a, a, source, Some((sa, sa)), Some(7));
            assert_eq!(
                blocked,
                match step {
                    0 => IssuedOnly,
                    3 => KnownHold,
                    _ => Unknown,
                }
            );
            for &(name, proof, current) in &scenarios {
                let answer = scoped(base_b, b, source, proof, current);
                assert_eq!(
                    answer,
                    if name == "separate" {
                        NewIdentity
                    } else {
                        IssuedOnly
                    }
                );
                let mut candidate = base_b;
                let captured = candidate.capture().unwrap();
                let committed = answer == NewIdentity && candidate.authorize(captured, b);
                assert_eq!(committed, name == "separate");
                if committed {
                    assert!(!candidate.authorize(captured, b));
                }
                // Without proof of separation this same clean B snapshot
                // cannot exclude a hidden writer that also touches B.
                assert_eq!(classify_now(base_b.live, b), NewIdentity);
                assert_eq!(
                    scoped(base_b, submission(other), source, proof, current),
                    KnownHold
                );
                let mut busy = base_b;
                assert!(busy.begin(4));
                assert_eq!(scoped(busy, b, source, proof, current), Unknown);
                let row = counts.entry(name).or_insert([0usize; 3]);
                row[0] += 1;
                row[1] += usize::from(committed);
                row[2] += usize::from(answer != NewIdentity);
            }
        }
        // The scope assertion itself is an assumption. A hidden dependency
        // omitted by a falsely "complete" mapping cannot be detected here.
        let mut shared = sb;
        shared.domains[2] = sa.domains[2];
        assert_eq!(
            scoped(base_b, b, source, Some((sa, shared)), Some(7)),
            IssuedOnly
        );
        assert_eq!(
            scoped(base_b, b, source, Some((sa, sb)), Some(7)),
            NewIdentity
        );
    }
    assert_eq!(counts.len(), 15);
    for (name, [total, continued, held]) in counts {
        assert_eq!(total, 48);
        println!("SCP139,{name},{total},{continued},{held}");
    }
}

#[path = "scope_commit140.rs"]
mod scope_commit140;
