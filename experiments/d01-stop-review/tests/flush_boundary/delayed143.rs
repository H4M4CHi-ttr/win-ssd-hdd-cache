//! One matching delivery may update one pending period only.
use super::*;
type Period = (u64, u64);

fn event_eq(a: Event, b: Event) -> bool {
    match (a, b) {
        (Event::Enter, Event::Enter)
        | (Event::Exit, Event::Exit)
        | (Event::Quiet, Event::Quiet) => true,
        (Event::Add(x), Event::Add(y)) => x == y,
        _ => false,
    }
}
fn merge(existing: &[Row], incoming: &[Row]) -> Option<Vec<Row>> {
    let mut records = BTreeMap::new();
    for r in existing.iter().chain(incoming) {
        if let Some(previous) = records.insert(r.n, r.event) {
            if !event_eq(previous, r.event) {
                return None;
            }
        }
    }
    Some(
        records
            .into_iter()
            .map(|(n, event)| Row { n, event })
            .collect(),
    )
}
fn deliver(
    pending: &mut BTreeSet<Period>,
    base: Gate<'_>,
    sub: Submission,
    source: Ticket,
    mid: Mapping,
    restored: Mapping,
    expected: Period,
    seal: Seal,
    existing: &[Row],
    incoming: &[Row],
) -> bool {
    let (start, n) = expected;
    if !pending.contains(&expected)
        || seal.first != n
        || seal.last != n + 4
        || seal.versions[0] != start
    {
        return false;
    }
    let Some(merged) = merge(existing, incoming) else {
        return false;
    };
    let (a, b) = mid.proof.unwrap();
    let (x, y) = restored.proof.unwrap();
    let mut scratch = base;
    let answer = evaluate_at(
        start,
        &mut scratch,
        sub,
        source,
        version(a, b, start + 1),
        version(x, y, start + 2),
        Some(seal),
        &merged,
        Some(n + 4),
    );
    answer == Result141::New && pending.remove(&expected)
}
pub(super) fn test_one(
    base: Gate<'_>,
    sub: Submission,
    source: Ticket,
    mid: Mapping,
    restored: Mapping,
    first: Seal,
    clean: [Row; 5],
    pending: &BTreeSet<Period>,
    pattern: usize,
) {
    assert_eq!(pending.len(), 2);
    let mut deliveries = vec![];
    for idx in 0..2 {
        let mut live = base;
        let saved = live.capture().unwrap();
        let start = 7 + 2 * idx as u64;
        let n = 100 + 5 * idx as u64;
        let key = (start, n);
        let other = (16 - start, 205 - n);
        assert!(pending.contains(&key) && pending.contains(&other));
        let seal = Seal {
            versions: [start, start + 1, start + 2],
            first: n,
            last: n + 4,
            ..first
        };
        let full = clean.map(|r| Row {
            n: n + (r.n - 100),
            ..r
        });
        let kind = (pattern >> (2 * idx)) & 3;
        let (existing, incoming) = match kind {
            1 => (vec![full[0], full[1], full[3], full[4]], vec![full[2]]),
            2 => (vec![], full.to_vec()),
            3 => {
                let mut changed = full;
                changed[2].event = Event::Add(first.candidate);
                (changed.to_vec(), changed.to_vec())
            }
            _ => unreachable!(),
        };
        let mut work = pending.clone();
        let update = |w: &mut BTreeSet<Period>, s: Seal, data: &[Row]| {
            deliver(w, base, sub, source, mid, restored, key, s, &existing, data)
        };
        // Misbound data cannot clear either period.
        assert!(!update(
            &mut work,
            Seal {
                versions: [other.0, other.0 + 1, other.0 + 2],
                ..seal
            },
            &incoming
        ));
        assert!(!update(
            &mut work,
            Seal {
                snapshot: seal.snapshot - 1,
                ..seal
            },
            &incoming
        ));
        assert!(!update(&mut work, seal, &incoming[..incoming.len() - 1]));
        if kind == 3 {
            // A later quiet row cannot erase the original unreflected addition.
            assert!(merge(&existing, &full).is_none());
            assert!(!update(&mut work, seal, &full));
        }
        assert_eq!(&work, pending);
        let resolved = update(&mut work, seal, &incoming);
        assert_eq!(resolved, kind != 3);
        assert!(!update(&mut work, seal, &incoming));
        assert!(work.contains(&other));
        assert_eq!(work.contains(&key), !resolved);
        let (x, y) = restored.proof.unwrap();
        let current = version(x, y, 13);
        let allowed = work.is_empty() && commit140(&mut live, saved, sub, source, current, current);
        assert!(!allowed && live.live.committed.is_none() && live.seq == base.seq);
        let label = |k: usize| ["clean", "gap", "absent", "unreflected"][k];
        println!(
            "LATE143,{},{},{},{start},{},{resolved},{},{allowed}",
            source.target,
            label(pattern & 3),
            label((pattern >> 2) & 3),
            label(kind),
            work.iter()
                .map(|p| p.0.to_string())
                .collect::<Vec<_>>()
                .join("|")
        );
        deliveries.push(both144::Delivery {
            key,
            seal,
            existing,
            incoming,
        });
    }
    both144::check(
        base,
        sub,
        source,
        mid,
        restored,
        pending,
        &deliveries,
        pattern,
    );
}
#[path = "both144.rs"]
mod both144;
