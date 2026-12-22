//! Synthetic identification only. Never derive coverage from agreement.
use super::*;

fn decide_at_cut(g: Gate<'_>, s: Submission, coverage: bool) -> Finding {
    if g.updating.is_some() {
        return Finding::Unknown;
    }
    match classify_now(g.live, s) {
        Finding::NewIdentity if !coverage => Finding::IssuedOnly,
        v => v,
    }
}

#[test]
fn untracked_writes_and_the_limit_of_rereading() {
    use Finding::*;
    let old = LIVE;
    let key = Ticket { request: 42, ..old };
    let other = Ticket { request: 44, ..old };
    let s = Submission {
        original: Some(key),
        actor: Authority {
            generation: 8,
            grant: Grant {
                request: key,
                worker: 1,
                slot: MAX,
            },
        },
    };
    let item = |number, revision, key| Item {
        number,
        revision,
        key,
        image: initial(key),
    };
    let rows2 = [item(0, 2, old)];
    let rows3 = [item(0, 3, old), item(1, 3, other)];
    let rows4 = [item(0, 4, old), item(1, 4, other), item(2, 4, key)];
    let inv = |revision, expected| Inventory { revision, expected };
    let i2 = inv(2, vec![old]);
    let i3 = inv(3, vec![old, other]);
    let i4 = inv(4, vec![old, other, key]);
    let mut base = Gate {
        seq: 10,
        updating: None,
        live: Current {
            lists: (2, &rows2, &i2),
            latest: 2,
            birth: Birth {
                original: key,
                issuer_serial: 2,
            },
            committed: None,
        },
    };
    // A registered update finishes normally. It cannot vouch for the next one.
    assert!(base.begin(3));
    base.live.lists = (3, &rows3, &i3);
    base.live.latest = 3;
    base.live.birth.issuer_serial = 3;
    assert!(base.finish(3, true));
    let saved = base.capture().unwrap();
    assert_eq!(decide_at_cut(base, s, true), NewIdentity);
    assert_eq!(decide_at_cut(base, s, false), IssuedOnly);
    let mut tracked = base;
    assert!(tracked.begin(4));
    assert!(!tracked.authorize(saved, s));
    assert_eq!(decide_at_cut(tracked, s, true), Unknown);

    let mut samples = 0;
    for path in ["LIG", "ILG", "GLI", "GIL", "LGI", "IGL"] {
        let mut g = base;
        // The update has begun in the fixture only. There is no visible begin.
        for step in 0..=3 {
            if step > 0 {
                match path.as_bytes()[step - 1] {
                    b'L' => g.live.lists = (4, &rows4, g.live.lists.2),
                    b'I' => g.live.lists.2 = &i4,
                    b'G' => {
                        g.live.latest = 4;
                        g.live.birth.issuer_serial = 4;
                    }
                    _ => unreachable!(),
                }
            }
            assert_eq!(g.seq, saved.0);
            let reread = classify_now(g.live, s);
            let safe = decide_at_cut(g, s, false);
            let mut blind = g;
            let accepted = blind.authorize(saved, s);
            assert!(accepted);
            assert_eq!(
                reread,
                match step {
                    0 => NewIdentity,
                    3 => KnownHold,
                    _ => Unknown,
                }
            );
            assert_ne!(safe, NewIdentity);
            assert_eq!(
                safe,
                match step {
                    0 => IssuedOnly,
                    3 => KnownHold,
                    _ => Unknown,
                }
            );
            let fresh = g.capture().unwrap();
            let mut recheck = g;
            assert_eq!(recheck.authorize(fresh, s), step == 0);
            if step == 0 {
                assert_eq!(decide_at_cut(g, s, false), decide_at_cut(base, s, false));
            }
            println!("UNW138,{path},{step},{accepted},{reread:?},{safe:?}");
            samples += 1;
        }
        // Even a full read before these writes is stale at the commit.
        let mut late = g;
        assert!(late.authorize(saved, s));
        assert_eq!(late.live.latest, 3); // stale image also rewrites the snapshot
        assert_eq!(g.live.latest, 4);
    }
    assert_eq!(samples, 24);
    // Same version and cardinality; only the independently retained list
    // exposes a substitution. A shared omission is indistinguishable.
    let hidden = [item(0, 3, old), item(1, 3, key)];
    let independent = inv(3, vec![old, key]);
    let mut mismatch = base;
    mismatch.live.lists.1 = &hidden;
    assert_eq!(classify_now(mismatch.live, s), IssuedOnly);
    mismatch.live.lists.2 = &independent;
    assert_eq!(classify_now(mismatch.live, s), KnownHold);
    let mut common = mismatch;
    common.live.lists = base.live.lists;
    assert_eq!(classify_now(common.live, s), NewIdentity);
    assert_eq!(decide_at_cut(common, s, false), IssuedOnly);
}

#[path = "scope139.rs"]
mod scope139;
