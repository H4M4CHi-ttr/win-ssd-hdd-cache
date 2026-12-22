//! A separately bounded synthetic interval. Sequence coverage and
//! faithful event contents are assumptions, not inferred from two lists.
use super::*;
#[derive(Clone, Copy)]
enum Event {
    Enter,
    Quiet,
    Add(Ticket),
    Unknown,
    Exit,
}
#[derive(Clone, Copy)]
struct Row {
    n: u64,
    event: Event,
}
#[derive(Clone, Copy)]
struct Seal {
    source: Ticket,
    candidate: Ticket,
    domain: u8,
    versions: [u64; 3],
    first: u64,
    last: u64,
    snapshot: u64,
    revision: u64,
}
#[derive(Debug, PartialEq, Eq)]
enum Result141 {
    Hold,
    KnownHold,
    New,
}

fn evaluate(
    gate: &mut Gate<'_>,
    sub: Submission,
    src: Ticket,
    shared: Mapping,
    restored: Mapping,
    interval: Option<Seal>,
    rows: &[Row],
    trusted_end: Option<u64>,
) -> Result141 {
    evaluate_at(
        7,
        gate,
        sub,
        src,
        shared,
        restored,
        interval,
        rows,
        trusted_end,
    )
}
fn evaluate_at(
    start: u64,
    gate: &mut Gate<'_>,
    sub: Submission,
    src: Ticket,
    shared: Mapping,
    restored: Mapping,
    interval: Option<Seal>,
    rows: &[Row],
    trusted_end: Option<u64>,
) -> Result141 {
    use Result141::*;
    let (Some(key), Some(seal), Some((a, b)), Some((x, y))) =
        (sub.original, interval, shared.proof, restored.proof)
    else {
        return Hold;
    };
    if seal.source != src
        || seal.candidate != key
        || seal.versions != [start, start + 1, start + 2]
        || shared.revision != Some(seal.versions[1])
        || restored.revision != Some(seal.versions[2])
        || !a.exhaustive
        || !b.exhaustive
        || a.target != src.target
        || b.target != key.target
        || a.generation != src.generation
        || b.generation != key.generation
        || a.topology != start + 1
        || b.topology != start + 1
        || a.domains[3] != Some(seal.domain)
        || b.domains[3] != Some(seal.domain)
        || !disjoint(x, y, src, key, restored.revision)
        || trusted_end != Some(seal.last)
        || gate.seq != seal.snapshot
        || gate.live.latest != seal.revision
        || gate.updating.is_some()
        || gate.live.committed.is_some()
    {
        return Hold;
    }
    let Some(saved) = gate.capture() else {
        return Hold;
    };
    let (version, items, inv) = gate.live.lists;
    if version != seal.revision
        || !complete(version, items, Some(inv))
        || rows.len() < 2
        || rows.first().map(|e| e.n) != Some(seal.first)
        || rows.last().map(|e| e.n) != Some(seal.last)
    {
        return Hold;
    }
    let mut added = false;
    for (idx, row) in rows.iter().enumerate() {
        if seal.first.checked_add(idx as u64) != Some(row.n) {
            return Hold;
        }
        match row.event {
            Event::Enter if idx == 0 => {}
            Event::Exit if idx + 1 == rows.len() => {}
            Event::Quiet if idx > 0 && idx + 1 < rows.len() => {}
            Event::Add(id) if idx > 0 && idx + 1 < rows.len() => {
                if !items.iter().any(|r| r.key == id) {
                    return Hold;
                }
                added |= id == key;
            }
            _ => return Hold,
        }
    }
    if added || items.iter().any(|r| r.key == key) {
        return KnownHold;
    }
    if commit140(gate, saved, sub, src, restored, restored) {
        New
    } else {
        Hold
    }
}
pub(super) fn audit(
    base: Gate<'_>,
    sub: Submission,
    source: Ticket,
    mid: Mapping,
    restored: Mapping,
) {
    use Result141::*;
    let key = sub.original.unwrap();
    let old = base.live.lists.1[0];
    let unrelated = Ticket { request: 44, ..key };
    let seal = Seal {
        source,
        candidate: key,
        domain: mid.proof.unwrap().0.domains[3].unwrap(),
        versions: [7, 8, 9],
        first: 100,
        last: 104,
        snapshot: base.seq,
        revision: 3,
    };
    let clean = [
        Row {
            n: 100,
            event: Event::Enter,
        },
        Row {
            n: 101,
            event: Event::Quiet,
        },
        Row {
            n: 102,
            event: Event::Quiet,
        },
        Row {
            n: 103,
            event: Event::Quiet,
        },
        Row {
            n: 104,
            event: Event::Exit,
        },
    ];
    cycles142::check(base, sub, source, mid, restored, seal, clean);
    let mut changed = clean;
    changed[2].event = Event::Add(key);
    let mut unknown = clean;
    unknown[2].event = Event::Unknown;
    let mut duplicate = clean;
    duplicate[2] = clean[1];
    let mut gap = clean.to_vec();
    gap.remove(2);
    let mut reordered = clean;
    reordered.swap(1, 2);
    let mut other = clean;
    other[2].event = Event::Add(unrelated);
    type Case<'a> = (&'a str, Option<Seal>, &'a [Row], Option<u64>, Result141);
    let cases: [Case<'_>; 14] = [
        ("complete_quiet", Some(seal), &clean, Some(104), New),
        ("restored_only", None, &[], None, Hold),
        ("missing_enter", Some(seal), &clean[1..], Some(104), Hold),
        ("missing_exit", Some(seal), &clean[..4], Some(104), Hold),
        ("middle_gap", Some(seal), &gap, Some(104), Hold),
        ("duplicate", Some(seal), &duplicate, Some(104), Hold),
        ("reordered", Some(seal), &reordered, Some(104), Hold),
        ("unknown_event", Some(seal), &unknown, Some(104), Hold),
        (
            "wrong_binding",
            Some(Seal {
                candidate: unrelated,
                ..seal
            }),
            &clean,
            Some(104),
            Hold,
        ),
        (
            "wrong_domain",
            Some(Seal { domain: 99, ..seal }),
            &clean,
            Some(104),
            Hold,
        ),
        ("unverified_end", Some(seal), &clean, None, Hold),
        (
            "snapshot_changed",
            Some(Seal {
                snapshot: base.seq - 1,
                ..seal
            }),
            &clean,
            Some(104),
            Hold,
        ),
        (
            "candidate_missing_from_list",
            Some(seal),
            &changed,
            Some(104),
            Hold,
        ),
        (
            "other_missing_from_list",
            Some(seal),
            &other,
            Some(104),
            Hold,
        ),
    ];
    for (tag, proof, rows, end, want) in cases {
        let mut blind = base;
        assert!(commit140(
            &mut blind,
            base.capture().unwrap(),
            sub,
            source,
            restored,
            restored
        ));
        let mut g = base;
        let got = evaluate(&mut g, sub, source, mid, restored, proof, rows, end);
        assert_eq!(got, want, "{tag}");
        assert_eq!(g.live.committed.is_some(), got == New);
        assert_eq!(
            evaluate(&mut g, sub, source, mid, restored, proof, rows, end),
            Hold
        );
        println!(
            "INT141,{source_id},{tag},New,{got:?}",
            source_id = source.target
        );
    }
    for (id, events, want, tag) in [
        (key, changed, KnownHold, "candidate_reconciled"),
        (unrelated, other, New, "other_reconciled"),
    ] {
        let updated = [
            Item { revision: 4, ..old },
            Item {
                number: 1,
                revision: 4,
                key: id,
                image: initial(id),
            },
        ];
        let inventory = Inventory {
            revision: 4,
            expected: vec![old.key, id],
        };
        let mut g = base;
        assert!(g.begin(4));
        g.live.lists = (4, &updated, &inventory);
        g.live.latest = 4;
        g.live.birth.issuer_serial = 4;
        assert!(g.finish(4, true));
        let mut blind = g;
        let legacy = commit140(
            &mut blind,
            g.capture().unwrap(),
            sub,
            source,
            restored,
            restored,
        );
        assert_eq!(legacy, id != key);
        let completed = Seal {
            snapshot: g.seq,
            revision: 4,
            ..seal
        };
        let got = evaluate(
            &mut g,
            sub,
            source,
            mid,
            restored,
            Some(completed),
            &events,
            Some(104),
        );
        assert_eq!(got, want);
        assert_eq!(g.live.committed.is_some(), got == New);
        assert!(g.live.lists.1.iter().any(|r| r.key == old.key));
        println!(
            "INT141,{},{tag},{},{got:?}",
            source.target,
            if legacy { "New" } else { "KnownHold" }
        );
    }
    // Indistinguishable if a hidden change is omitted from BOTH lists AND
    // replaced by a quiet event in the trusted source. Not a safe verdict.
    let mut invisible = base;
    assert_eq!(
        evaluate(
            &mut invisible,
            sub,
            source,
            mid,
            restored,
            Some(seal),
            &clean,
            Some(104)
        ),
        New
    );
}

#[path = "cycles142.rs"]
mod cycles142;
