//! Check subject, list revision and both sides of the dependency mapping
//! in the same serialized transition as classification. No I/O authorization.
use super::*;

#[derive(Clone, Copy)]
struct Mapping {
    proof: Option<(Scope, Scope)>,
    revision: Option<u64>,
}
fn preserves(old: Scope, current: Scope) -> bool {
    old.target == current.target
        && old.generation == current.generation
        && old.topology == current.topology
        && old.exhaustive == current.exhaustive
        && old.domains == current.domains
}
fn commit140<'a>(
    gate: &mut Gate<'a>,
    saved: (u64, Current<'a>),
    request: Submission,
    source: Ticket,
    original: Mapping,
    live: Mapping,
) -> bool {
    let (Some((a, b)), Some((x, y))) = (original.proof, live.proof) else {
        return false;
    };
    original.revision.is_some()
        && original.revision == live.revision
        && preserves(a, x)
        && preserves(b, y)
        && scoped(*gate, request, source, live.proof, live.revision) == Finding::NewIdentity
        && gate.authorize(saved, request)
}
fn version(a: Scope, b: Scope, n: u64) -> Mapping {
    Mapping {
        proof: Some((Scope { topology: n, ..a }, Scope { topology: n, ..b })),
        revision: Some(n),
    }
}

pub(super) fn check(base: Gate<'_>, request: Submission, source: Ticket, a: Scope, b: Scope) {
    let original = version(a, b, 7);
    let saved = base.capture().unwrap();
    assert_eq!(
        scoped(base, request, source, original.proof, original.revision),
        Finding::NewIdentity
    );
    let mut scenarios = vec![
        ("no_change", original, true, true),
        ("new_version", version(a, b, 8), false, true),
        (
            "revision_unavailable",
            Mapping {
                revision: None,
                ..original
            },
            false,
            false,
        ),
        (
            "proof_unavailable",
            Mapping {
                proof: None,
                ..original
            },
            false,
            false,
        ),
        (
            "revision_first",
            Mapping {
                revision: Some(8),
                ..original
            },
            false,
            false,
        ),
        (
            "proof_first",
            Mapping {
                revision: Some(7),
                ..version(a, b, 8)
            },
            false,
            false,
        ),
        (
            "incomplete",
            version(
                a,
                Scope {
                    exhaustive: false,
                    ..b
                },
                7,
            ),
            false,
            false,
        ),
        (
            "target_replaced",
            version(
                a,
                Scope {
                    generation: b.generation + 1,
                    ..b
                },
                7,
            ),
            false,
            false,
        ),
        (
            "source_replaced",
            version(
                Scope {
                    generation: a.generation + 1,
                    ..a
                },
                b,
                7,
            ),
            false,
            false,
        ),
    ];
    for (k, name) in [
        "owner",
        "holds",
        "inventory",
        "issuer",
        "counter",
        "cross_role",
    ]
    .into_iter()
    .enumerate()
    {
        let mut shared = b;
        shared.domains[k % 5] = a.domains[if k == 5 { 2 } else { k }];
        scenarios.push((name, version(a, shared, 8), false, false));
        let mut same_serial = original;
        same_serial.proof = Some((a, shared));
        let label = [
            "same_owner",
            "same_holds",
            "same_inventory",
            "same_issuer",
            "same_counter",
            "same_cross",
        ][k];
        scenarios.push((label, same_serial, false, false));
    }
    let mut source_changed = a;
    source_changed.domains[4] = b.domains[1];
    scenarios.push(("source_shares", version(source_changed, b, 7), false, false));
    // A temporary sharing interval ends; the current mapping alone looks
    // independent again, but the original authorization has expired.
    let mut affected = b;
    affected.domains[3] = a.domains[3];
    let mid = version(a, affected, 8);
    interval141::audit(base, request, source, mid, version(a, b, 9));
    assert_ne!(
        scoped(base, request, source, mid.proof, mid.revision),
        Finding::NewIdentity
    );
    scenarios.push(("restored", version(a, b, 9), false, true));
    for (name, current, may_commit, may_recapture) in scenarios {
        let mut blind = base;
        let cached = blind.authorize(saved, request);
        assert!(cached);
        let serial_only = original.revision == current.revision && cached;
        let mut safe = base;
        let accepted = commit140(&mut safe, saved, request, source, original, current);
        assert_eq!(accepted, may_commit);
        assert_eq!(safe.live.committed.is_some(), accepted);
        if !accepted {
            assert_eq!(safe.seq, base.seq);
        }
        let mut fresh = false;
        if !accepted {
            let reread = safe.capture().unwrap();
            fresh = commit140(&mut safe, reread, request, source, current, current);
            assert_eq!(fresh, may_recapture);
        }
        assert!(!commit140(
            &mut safe, saved, request, source, original, current
        ));
        let held = base.live.lists.1[0].key;
        let existing = Submission {
            original: Some(held),
            actor: Authority {
                grant: Grant {
                    request: held,
                    ..request.actor.grant
                },
                ..request.actor
            },
        };
        assert_eq!(
            scoped(safe, existing, source, current.proof, current.revision),
            Finding::KnownHold
        );
        println!(
            "SCP140,{},{name},{cached},{serial_only},{accepted},{fresh}",
            source.target
        );
    }
    // Unreported dependency is indistinguishable if both reads falsely
    // claim complete coverage. This fault is outside the verified premise.
    let mut hidden = base;
    assert!(commit140(
        &mut hidden,
        saved,
        request,
        source,
        original,
        original
    ));
    let mut blocked = base;
    assert!(blocked.begin(4));
    assert!(!commit140(
        &mut blocked,
        saved,
        request,
        source,
        original,
        original
    ));
}

#[path = "interval141.rs"]
mod interval141;
