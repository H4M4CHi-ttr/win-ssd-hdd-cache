//! In-memory durable-image fiction only. Entry and watermark writes are
//! individually atomic; no transaction spanning them is assumed.
use super::*;
#[derive(Clone, Copy)]
enum Field {
    Entry,
    Watermark,
}
fn update(image: &mut Image, key: Ticket, field: Field) {
    match field {
        Field::Entry => {
            image.entry = Some(Entry {
                key,
                revision: 2,
                consumed: true,
            })
        }
        Field::Watermark => image.watermark = Some(2),
    }
}
fn local_recovery(key: Ticket, img: Image) -> State {
    // This is recovery, not creation of a new request. Local agreement on
    // "fresh" cannot distinguish a restart from joint rollback.
    match restart(key, img) {
        State::Spent => State::Spent,
        _ => State::Hold,
    }
}
fn anchored(key: Ticket, img: Image, independent: Option<(Ticket, u64)>) -> State {
    match independent {
        Some((bound, rev)) if bound == key && img.watermark == Some(rev) => restart(key, img),
        _ => State::Hold,
    }
}
fn prepare(key: Ticket, mut img: Image, first: Field) -> (Image, Image) {
    assert_eq!(restart(key, img), State::Fresh);
    update(&mut img, key, first);
    let partial = img;
    update(
        &mut img,
        key,
        match first {
            Field::Entry => Field::Watermark,
            Field::Watermark => Field::Entry,
        },
    );
    (partial, img)
}
fn can_send(key: Ticket, img: Image, confirmed: bool, live_once: &mut bool) -> bool {
    if !confirmed || !*live_once || restart(key, img) != State::Spent {
        return false;
    }
    *live_once = false;
    true
}
fn view(img: Image) -> (Ticket, u64, bool, Option<u64>) {
    let e = img.entry.unwrap();
    (e.key, e.revision, e.consumed, img.watermark)
}

#[test]
fn interruption_and_recovery_of_separate_updates() {
    let key = LIVE;
    let mut seen = BTreeSet::new();
    let mut counts = [[0usize; 6]; 2];
    for line in include_str!("../../fixtures/receipt129.csv")
        .lines()
        .skip(1)
    {
        let f: Vec<_> = line.split(',').collect();
        assert!(seen.insert(f[..4].join(",")));
        let sent = f[4] == "1";
        let effect = f[5] == "1";
        assert!(!effect || sent);
        for (idx, first) in [Field::Entry, Field::Watermark].into_iter().enumerate() {
            let old = initial(key);
            let (partial, both) = prepare(key, old, first);
            let mut available = true;
            assert!(!can_send(key, old, true, &mut available));
            assert!(!can_send(key, partial, true, &mut available));
            assert!(!can_send(key, both, false, &mut available));
            assert_eq!(restart(key, partial), State::Hold);
            assert_eq!(restart(key, both), State::Spent);
            if sent {
                assert!(can_send(key, both, true, &mut available));
                assert!(!can_send(key, both, true, &mut available));
            }
            // Drop all in-flight authority on restart. A repaired marker
            // may classify a request, never issue a new live grant.
            let (entry_back, watermark_back) = (
                Image {
                    entry: old.entry,
                    ..both
                },
                Image {
                    watermark: old.watermark,
                    ..both
                },
            );
            let rolled = Image {
                entry: old.entry,
                watermark: old.watermark,
                ..both
            };
            assert!(view(rolled) == view(old));
            let mut same_key = key;
            same_key.generation += 1;
            for (stage, img, may_have_sent, anchor, expected) in [
                ("before", old, false, 1, State::Hold),
                ("first_only", partial, false, 1, State::Hold),
                ("both_unconfirmed", both, false, 1, State::Spent),
                ("confirmed_before_send", both, false, 2, State::Spent),
                ("after_transport", both, sent, 2, State::Spent),
                ("rollback_entry", entry_back, sent, 2, State::Hold),
                ("rollback_watermark", watermark_back, sent, 2, State::Hold),
                ("rollback_both", rolled, sent, 2, State::Hold),
            ] {
                let local = local_recovery(key, img);
                let protected = anchored(key, img, Some((key, anchor)));
                let naive = restart(key, img);
                assert_eq!(local, expected);
                if local == State::Hold {
                    resubmit132::check(
                        key,
                        img,
                        f[0].parse().unwrap(),
                        idx,
                        stage,
                        &f[..4].join(","),
                    );
                }
                assert_eq!(anchored(key, img, None), State::Hold);
                assert_eq!(anchored(key, img, Some((same_key, anchor))), State::Hold);
                assert_eq!(
                    protected,
                    match stage {
                        "before" => State::Fresh,
                        "confirmed_before_send" | "after_transport" => State::Spent,
                        _ => State::Hold,
                    }
                );
                let mut live = false;
                assert!(!can_send(key, img, true, &mut live));
                assert_ne!(local, State::Fresh);
                if may_have_sent {
                    assert_ne!(protected, State::Fresh);
                }
                let risk = may_have_sent && naive == State::Fresh;
                assert_eq!(risk, stage == "rollback_both" && sent);
                if stage == "rollback_both" {
                    // A supposed anchor that rolled back too is not independent.
                    assert_eq!(anchored(key, img, Some((key, 1))), State::Fresh);
                }
                let a = &mut counts[idx];
                for (n, v) in a.iter_mut().zip([
                    true,
                    local == State::Spent,
                    local == State::Hold,
                    risk,
                    risk && effect,
                    protected == State::Fresh,
                ]) {
                    *n += usize::from(v);
                }
                println!(
                    "SPL131,{idx},{},{stage},{may_have_sent},{naive:?},{local:?},{protected:?},{risk}",
                    f[..4].join(",")
                );
            }
            // Continue only the missing half on a proven interrupted
            // pre-send path with a known write order. A fresh process
            // cannot infer this provenance from the pair alone.
            let mut repaired = partial;
            assert!(view(partial) == view(if idx == 0 { watermark_back } else { entry_back }));
            let field = if idx == 0 {
                Field::Watermark
            } else {
                Field::Entry
            };
            update(&mut repaired, key, field);
            assert!(view(repaired) == view(both));
            let mut no_grant = false;
            assert!(!can_send(key, repaired, true, &mut no_grant));
            assert_eq!(local_recovery(key, repaired), State::Spent);
        }
    }
    assert_eq!(seen.len(), 80);
    assert_eq!(counts, [[640, 240, 400, 72, 40, 80]; 2]);
    println!("SUM131 {counts:?}");
}

#[path = "resubmit132.rs"]
mod resubmit132;
