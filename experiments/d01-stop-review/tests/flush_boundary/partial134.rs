//! A current header does not imply a complete list. Expected identities
//! below are a separate synthetic inventory, never inferred from the list.
use super::*;

#[derive(Clone, Copy)]
struct Item {
    number: usize,
    revision: u64,
    key: Ticket,
    image: Image,
}
struct Inventory {
    revision: u64,
    expected: Vec<Ticket>,
}
fn complete(rev: u64, rows: &[Item], external: Option<&Inventory>) -> bool {
    let Some(inv) = external else {
        return false;
    };
    if inv.revision != rev || inv.expected.len() != rows.len() {
        return false;
    }
    inv.expected.iter().enumerate().all(|(n, k)| {
        !inv.expected[..n].contains(k)
            && rows
                .iter()
                .filter(|r| {
                    r.number == n
                        && r.key == *k
                        && r.revision == rev
                        && r.image.entry.is_some_and(|e| e.key == *k)
                        && local_recovery(*k, r.image) == State::Hold
                })
                .count()
                == 1
    })
}
fn classify(
    rev: u64,
    rows: &[Item],
    external: Option<&Inventory>,
    s: Submission,
    birth: Birth,
) -> Finding {
    let Some(key) = s.original else {
        return Finding::Unknown;
    };
    if s.actor.grant.request != key {
        return Finding::Unknown;
    }
    let Some(inv) = external.filter(|inv| inv.revision == rev) else {
        return Finding::Unknown;
    };
    if rows.iter().any(|r| {
        r.key == key
            && r.revision == rev
            && inv.expected.get(r.number) == Some(&key)
            && r.image.entry.is_some_and(|e| e.key == key)
            && local_recovery(key, r.image) == State::Hold
    }) {
        return Finding::KnownHold;
    }
    if birth.issuer_serial != rev || birth.original != key {
        return Finding::Unknown;
    }
    if complete(rev, rows, Some(inv)) {
        Finding::NewIdentity
    } else {
        Finding::IssuedOnly
    }
}
pub(super) fn audit(
    old: Ticket,
    img: Image,
    retry: Submission,
    new: Submission,
    proof: Birth,
    order: usize,
    prior: &str,
    stage: &str,
) {
    use Finding::*;
    let other = Ticket {
        request: old.request + 2,
        ..old
    };
    let old_birth = Birth {
        original: old,
        issuer_serial: 2,
    };
    let inventory = Inventory {
        revision: 2,
        expected: vec![old, other],
    };
    let a = Item {
        number: 0,
        revision: 2,
        key: old,
        image: img,
    };
    let b = Item {
        number: 1,
        revision: 2,
        key: other,
        image: initial(other),
    };
    mixed135::audit(
        a, b, retry, new, old_birth, proof, &inventory, order, prior, stage,
    );
    let foreign = Ticket {
        generation: old.generation + 1,
        ..old
    };
    for (tag, rows) in [
        ("intact", vec![a, b]),
        ("reordered", vec![b, a]),
        ("omit_candidate", vec![b]),
        ("omit_other", vec![a]),
        ("duplicate", vec![b, b]),
        ("renumber_duplicate", vec![Item { number: 0, ..b }, b]),
        (
            "substitute",
            vec![
                Item {
                    key: foreign,
                    image: initial(foreign),
                    ..a
                },
                b,
            ],
        ),
        ("stale_item", vec![Item { revision: 1, ..a }, b]),
    ] {
        let current = |r: &&Item| r.revision == 2;
        let seen = rows.iter().filter(current).any(|r| r.key == old);
        let naive = !seen && old_birth.original == old && old_birth.issuer_serial == 2;
        let count_only = naive && rows.len() == 2;
        let full = complete(2, &rows, Some(&inventory));
        let held = classify(2, &rows, Some(&inventory), retry, old_birth);
        let fresh = classify(2, &rows, Some(&inventory), new, proof);
        assert_eq!(full, matches!(tag, "intact" | "reordered"));
        assert_eq!(held, if seen { KnownHold } else { IssuedOnly });
        assert_eq!(fresh, if full { NewIdentity } else { IssuedOnly });
        assert_ne!(held, NewIdentity);
        assert_eq!(classify(2, &rows, None, new, proof), Unknown);
        assert_eq!(
            classify(2, &rows, Some(&inventory), new, old_birth),
            Unknown
        );
        assert!(!complete(
            2,
            &rows,
            Some(&Inventory {
                revision: 1,
                expected: vec![old, other]
            })
        ));
        println!(
            "PART134,{order},{prior},{stage},{tag},{naive},{count_only},{full},{held:?},{fresh:?}"
        );
    }
}

#[test]
fn missing_tail_and_genuine_short_list_have_same_local_view() {
    let old = LIVE;
    let other = Ticket { request: 43, ..old };
    let rows = [Item {
        number: 0,
        revision: 2,
        key: other,
        image: initial(other),
    }];
    let s = Submission {
        actor: Authority {
            grant: Grant {
                request: old,
                worker: 1,
                slot: MAX,
            },
            generation: 8,
        },
        original: Some(old),
    };
    let proof = Birth {
        original: old,
        issuer_serial: 2,
    };
    let actual = Inventory {
        revision: 2,
        expected: vec![other, old],
    };
    let shorter = Inventory {
        revision: 2,
        expected: vec![other],
    };
    assert_eq!(
        classify(2, &rows, Some(&actual), s, proof),
        Finding::IssuedOnly
    );
    assert_eq!(classify(2, &rows, None, s, proof), Finding::Unknown);
    // If both sources omit the same suffix, this answer would be unsafe.
    assert_eq!(
        classify(2, &rows, Some(&shorter), s, proof),
        Finding::NewIdentity
    );
}

#[path = "mixed135.rs"]
mod mixed135;
