//! Pure in-memory journal fixtures. A watermark and the absence of a
//! send before durable consume are assumptions, not Windows guarantees.
use super::*;

#[derive(Clone, Copy)]
struct Entry {
    key: Ticket,
    revision: u64,
    consumed: bool,
}
#[derive(Clone, Copy)]
pub(super) struct Image {
    entry: Option<Entry>,
    watermark: Option<u64>,
    receipt: Option<Observation>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Hold,
    Spent,
    Fresh,
}
fn restart(expected: Ticket, j: Image) -> State {
    let (Some(e), Some(w)) = (j.entry, j.watermark) else {
        return State::Hold;
    };
    if e.key != expected || e.revision != w {
        return State::Hold;
    }
    if let Some(r) = j.receipt {
        if r.id.grant.request != expected || !e.consumed || r.result == Evidence129::Conflict {
            return State::Hold;
        }
    }
    if e.consumed {
        State::Spent
    } else {
        State::Fresh
    }
}
// The permit here models only the journal gate. It cannot override any
// independent permission, expiration, closure or return requirement.
fn claim(j: &mut Image, who: Authority, confirmed: bool) -> bool {
    let key = who.grant.request;
    if restart(key, *j) != State::Fresh {
        return false;
    }
    if !confirmed {
        j.watermark = None;
        return false;
    }
    let Some(next) = j.watermark.unwrap().checked_add(1) else {
        return false;
    };
    j.entry = Some(Entry {
        key,
        revision: next,
        consumed: true,
    });
    j.watermark = Some(next);
    true
}
fn initial(key: Ticket) -> Image {
    Image {
        entry: Some(Entry {
            key,
            revision: 1,
            consumed: false,
        }),
        watermark: Some(1),
        receipt: None,
    }
}

pub(super) fn record_before_send(id: Authority) -> Image {
    let mut stored = initial(id.grant.request);
    assert!(claim(&mut stored, id, true));
    stored
}
pub(super) fn audit(
    mut stored: Image,
    id: Authority,
    receipt: Observation,
    case: &str,
    yielded: bool,
    sealed: bool,
    effects: usize,
) {
    let key = id.grant.request;
    let old = initial(key);
    assert!(!claim(&mut stored, id, true));
    let mut successor = id;
    advance(&mut successor);
    successor.grant.worker = 1 - id.grant.worker;
    let mut wrong = stored.entry.unwrap();
    wrong.key.generation -= 1;
    let mut foreign = receipt;
    foreign.id.grant.request.request += 1;
    let mut wrong_request = stored.entry.unwrap();
    wrong_request.key.request += 1;
    let mut wrong_target = stored.entry.unwrap();
    wrong_target.key.target += 1;
    for (name, image, expected) in [
        ("marker", stored, State::Spent),
        (
            "marker_receipt",
            Image {
                receipt: Some(receipt),
                ..stored
            },
            if receipt.result == Evidence129::Conflict {
                State::Hold
            } else {
                State::Spent
            },
        ),
        (
            "absent",
            Image {
                entry: None,
                watermark: None,
                receipt: None,
            },
            State::Hold,
        ),
        (
            "receipt_only",
            Image {
                entry: None,
                watermark: None,
                receipt: Some(receipt),
            },
            State::Hold,
        ),
        (
            "no_watermark",
            Image {
                watermark: None,
                ..stored
            },
            State::Hold,
        ),
        (
            "older_unspent",
            Image {
                entry: old.entry,
                ..stored
            },
            State::Hold,
        ),
        (
            "wrong_generation",
            Image {
                entry: Some(wrong),
                ..stored
            },
            State::Hold,
        ),
        (
            "wrong_request",
            Image {
                entry: Some(wrong_request),
                ..stored
            },
            State::Hold,
        ),
        (
            "wrong_target",
            Image {
                entry: Some(wrong_target),
                ..stored
            },
            State::Hold,
        ),
        (
            "wrong_receipt",
            Image {
                receipt: Some(foreign),
                ..stored
            },
            State::Hold,
        ),
        (
            "unspent_with_receipt",
            Image {
                receipt: Some(receipt),
                ..old
            },
            State::Hold,
        ),
    ] {
        // Reconstruct with no volatile dispatched flag or worker-local history.
        let result = restart(key, image);
        assert_eq!(result, expected);
        let mut restored = image;
        for who in [id, successor, id, successor] {
            assert!(!claim(&mut restored, who, true));
            assert_eq!(restart(key, restored), expected);
        }
        // Ground truth appears only in the output, never in restart or claim.
        println!(
            "RST130,{},{yielded},{sealed},{case},{effects},{name},{result:?},0",
            id.grant.worker
        );
    }
    // Fault controls use isolated copies. No real second send occurs.
    let mut reset = initial(key);
    assert!(claim(&mut reset, successor, true)); // treating absence as fresh
    let mut common_rollback = old;
    assert!(claim(&mut common_rollback, successor, true)); // both records stale
    let mut per_worker = std::collections::BTreeSet::new();
    assert!(per_worker.insert((id.grant.worker, id.generation)));
    assert!(per_worker.insert((successor.grant.worker, successor.generation)));
}

#[test]
fn confirmed_consume_precedes_the_only_synthetic_send() {
    let id = Authority {
        grant: Grant {
            request: LIVE,
            worker: 0,
            slot: MAX,
        },
        generation: 7,
    };
    let clean = initial(LIVE);
    for acknowledged in [false, true] {
        let mut j = clean;
        let first = claim(&mut j, id, acknowledged);
        assert_eq!(first, acknowledged);
        if !acknowledged {
            // Unknown commit outcome after interruption: discard authority,
            // never recover from the unconfirmed in-memory view.
            assert!(j.watermark.is_none());
            assert_eq!(restart(LIVE, j), State::Hold);
        } else {
            assert_eq!(restart(LIVE, j), State::Spent);
        }
        assert!(!claim(&mut j, id, true));
    }
}

#[path = "split131.rs"]
mod split131;
