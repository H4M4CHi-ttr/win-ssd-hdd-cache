//! Both reads completed at generation 2. The guard is a shared change
//! sequence, NOT the individual snapshot labels. Reuse 116's commit cut.
use super::*;

#[derive(Clone, Copy)]
struct Current<'a> {
    lists: Snapshot<'a>,
    latest: u64,
    birth: Birth,
    committed: Option<Ticket>,
}
fn classify_now(c: Current<'_>, s: Submission) -> Finding {
    decide135(c.lists, Some(c.latest), s, c.birth)
}
fn confirm<'a>(
    seq: &mut u64,
    live: &mut Current<'a>,
    observed: u64,
    mut saved: Current<'a>,
    s: Submission,
) -> bool {
    if saved.committed.is_some() || classify_now(saved, s) != Finding::NewIdentity {
        return false;
    }
    saved.committed = s.original;
    install_at_revision(seq, live, observed, saved)
}
pub(super) fn check(
    a: Item,
    b: Item,
    retry: Submission,
    new: Submission,
    proof: Birth,
    inv: &Inventory,
    order: usize,
    prior: &str,
    stage: &str,
) {
    use Finding::*;
    let two = [a, b];
    let baseline = Current {
        lists: (2, &two, inv),
        latest: 2,
        birth: proof,
        committed: None,
    };
    assert_eq!(classify_now(baseline, new), NewIdentity);
    let mut positive = baseline;
    let mut seq = 0;
    assert!(confirm(&mut seq, &mut positive, 0, baseline, new));
    assert!(!confirm(&mut seq, &mut positive, 0, baseline, new));
    for added in [true, false] {
        let incoming = if added {
            proof.original
        } else {
            Ticket {
                request: 44,
                ..proof.original
            }
        };
        let three = [
            Item { revision: 3, ..a },
            Item { revision: 3, ..b },
            Item {
                number: 2,
                revision: 3,
                key: incoming,
                image: initial(incoming),
            },
        ];
        let inventory = Inventory {
            revision: 3,
            expected: vec![a.key, b.key, incoming],
        };
        let mut counters = [0usize; 6];
        for path in ["GLI", "GIL", "LIG", "ILG"] {
            for cut in 1..=3 {
                let mut current = baseline;
                let mut change_seq = 0;
                let snapshot = current;
                let captured = change_seq;
                for (index, event) in path.chars().enumerate() {
                    let mut next = current;
                    match event {
                        'G' => {
                            next.latest = 3;
                            next.birth.issuer_serial = 3;
                        }
                        'L' => {
                            next.lists.0 = 3;
                            next.lists.1 = &three;
                        }
                        'I' => next.lists.2 = &inventory,
                        _ => unreachable!(),
                    }
                    let v = change_seq;
                    assert!(install_at_revision(&mut change_seq, &mut current, v, next));
                    if index + 1 == cut {
                        // Blind decision, and a weaker check of the published
                        // generation alone, both use stale read results.
                        let cached = classify_now(snapshot, new) == NewIdentity;
                        let weak = cached && snapshot.latest == current.latest;
                        let at_boundary = classify_now(current, new);
                        assert_eq!(
                            at_boundary,
                            if cut < 3 {
                                Unknown
                            } else if added {
                                KnownHold
                            } else {
                                NewIdentity
                            }
                        );
                        assert!(!confirm(
                            &mut change_seq,
                            &mut current,
                            captured,
                            snapshot,
                            new
                        ));
                        assert!(current.committed.is_none());
                        assert_eq!(change_seq, cut as u64);
                        if cut < 3 {
                            let partial = current;
                            let version = change_seq;
                            assert!(!confirm(
                                &mut change_seq,
                                &mut current,
                                version,
                                partial,
                                new
                            ));
                        }
                        for (n, b) in counters.iter_mut().zip([
                            true,
                            cached,
                            weak,
                            cut < 3,
                            cut == 3 && added,
                            cut == 3 && !added,
                        ]) {
                            *n += usize::from(b);
                        }
                    }
                }
                let reread = current;
                let version = change_seq;
                assert_eq!(classify_now(reread, retry), KnownHold);
                assert_eq!(
                    classify_now(reread, new),
                    if added { KnownHold } else { NewIdentity }
                );
                assert_eq!(
                    confirm(&mut change_seq, &mut current, version, reread, new),
                    !added
                );
                assert!(!confirm(
                    &mut change_seq,
                    &mut current,
                    version,
                    reread,
                    new
                ));
                assert_eq!(current.committed.is_some(), !added);
                assert_eq!(classify_now(current, retry), KnownHold);
            }
        }
        let [cases, cached, weak, mixed, held, fresh] = counters;
        assert_eq!((cases, cached, weak, mixed), (12, 12, 4, 8));
        println!(
            "LST136,{order},{prior},{stage},{added},{cases},{cached},{weak},{mixed},{held},{fresh}"
        );
    }
}

#[path = "begin137.rs"]
mod begin137;
