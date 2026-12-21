//! One bounded fixture: an empty hold set and birth of 41 at revision 1,
//! then a complete hold set {41} and independent birth of 42 at revision 2.
//! Only the harness knows which snapshots were lost or rolled back.
use super::*;
#[derive(Clone, Copy)]
struct Lists {
    hold: Option<(u64, Option<(Ticket, Image)>)>,
    issuance: Option<Birth>,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Finding {
    KnownHold,
    Unknown,
    IssuedOnly,
    NewIdentity,
}
fn inspect_lists(l: Lists, s: Submission, trusted_revision: Option<u64>) -> Finding {
    use Finding::*;
    let Some(key) = s.original else {
        return Unknown;
    };
    let Some(rev) = trusted_revision else {
        return Unknown;
    };
    let mut complete = false;
    if let Some((v, item)) = l.hold
        && v == rev
    {
        if let Some((id, img)) = item {
            if local_recovery(id, img) != State::Hold {
                return Unknown;
            }
            if id == key {
                return KnownHold;
            }
        }
        complete = true;
    }
    if s.actor.grant.request != key {
        return Unknown;
    }
    if let Some(b) = l.issuance
        && b.issuer_serial == rev
        && b.original == key
    {
        if complete { NewIdentity } else { IssuedOnly }
    } else {
        Unknown
    }
}
fn blind(l: Lists, s: Submission) -> bool {
    // Deliberate fault: a missing entry is treated as permission.
    let Some(k) = s.original else { return false };
    !matches!(l.hold,Some((_,Some((id,_)))) if id==k) && l.issuance.is_some_and(|b| b.original == k)
}
pub(super) fn compare_lists(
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
    partial134::audit(old, img, retry, new, proof, order, prior, stage);
    for (h, hold) in [
        ("current", Some((2, Some((old, img))))),
        ("absent", None),
        ("rolled", Some((1, None))),
    ] {
        for (i, issuance) in [
            ("current", Some(proof)),
            ("absent", None),
            (
                "rolled",
                Some(Birth {
                    original: old,
                    issuer_serial: 1,
                }),
            ),
        ] {
            let lists = Lists { hold, issuance };
            let a = inspect_lists(lists, retry, Some(2));
            let b = inspect_lists(lists, new, Some(2));
            assert_eq!(a, if h == "current" { KnownHold } else { Unknown });
            assert_eq!(
                b,
                match (h, i) {
                    ("current", "current") => NewIdentity,
                    (_, "current") => IssuedOnly,
                    _ => Unknown,
                }
            );
            assert_eq!(
                inspect_lists(
                    lists,
                    Submission {
                        actor: new.actor,
                        ..retry
                    },
                    Some(2)
                ),
                a
            );
            assert_eq!(
                inspect_lists(
                    lists,
                    Submission {
                        original: None,
                        ..new
                    },
                    Some(2)
                ),
                Unknown
            );
            // A missing or stale complete hold set cannot rule out a later
            // hold even if there is a matching issuance record.
            for candidate in [new, retry] {
                assert_eq!(inspect_lists(lists, candidate, None), Unknown);
            }
            let false_new = blind(lists, retry);
            assert_eq!(false_new, h != "current" && i == "rolled");
            if h == "rolled" && i == "rolled" {
                // Identical inputs for a genuine earlier first submission
                // and a later retry if the freshness source also rolled back.
                assert_eq!(inspect_lists(lists, retry, Some(1)), NewIdentity);
                assert_eq!(inspect_lists(lists, retry, Some(2)), Unknown);
            }
            println!("LED133,{order},{prior},{stage},{h},{i},{a:?},{b:?},{false_new}");
        }
    }
}

#[test]
fn birth_does_not_override_an_existing_hold() {
    let key = LIVE;
    let s = Submission {
        actor: Authority {
            grant: Grant {
                request: key,
                worker: 1,
                slot: MAX,
            },
            generation: 8,
        },
        original: Some(key),
    };
    let lists = Lists {
        hold: Some((2, Some((key, initial(key))))),
        issuance: Some(Birth {
            original: key,
            issuer_serial: 2,
        }),
    };
    assert_eq!(inspect_lists(lists, s, Some(2)), Finding::KnownHold);
    assert!(!blind(lists, s));
}

#[path = "partial134.rs"]
mod partial134;
