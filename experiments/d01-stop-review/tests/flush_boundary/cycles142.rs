//! Reuse the one-interval oracle on scratch copies. No single interval
//! may commit an identity in the shared gate.
use super::*;

pub(super) fn check(
    base: Gate<'_>,
    sub: Submission,
    source: Ticket,
    mid: Mapping,
    restored: Mapping,
    first: Seal,
    clean: [Row; 5],
) {
    let (a, b) = mid.proof.unwrap();
    let (x, y) = restored.proof.unwrap();
    let mut cases = 0;
    for length in [2usize, 3] {
        for pattern in 0usize..4usize.pow((length - 1) as u32) {
            let mut live = base;
            let snapshot = live.capture().unwrap();
            let mut pending = BTreeSet::new();
            let mut expected = vec![];
            let mut last = restored;
            for index in 0..length {
                // Inventory of intervals is independent of delivered rows.
                let start = 7 + 2 * index as u64;
                let versions = [start, start + 1, start + 2];
                let n = 100 + 5 * index as u64;
                let seal = Seal {
                    versions,
                    first: n,
                    last: n + 4,
                    ..first
                };
                let shared = version(a, b, start + 1);
                last = version(x, y, start + 2);
                let mut rows = clean.map(|r| Row {
                    n: r.n + n - 100,
                    ..r
                });
                let kind = (pattern >> (2 * index)) & 3;
                let key = (start, n);
                assert!(pending.insert(key));
                let mut local = base;
                let answer = match kind {
                    0 => evaluate_at(
                        start,
                        &mut local,
                        sub,
                        source,
                        shared,
                        last,
                        Some(seal),
                        &rows,
                        Some(n + 4),
                    ),
                    1 => evaluate_at(
                        start,
                        &mut local,
                        sub,
                        source,
                        shared,
                        last,
                        Some(seal),
                        &[rows[0], rows[1], rows[3], rows[4]],
                        Some(n + 4),
                    ),
                    2 => evaluate_at(
                        start,
                        &mut local,
                        sub,
                        source,
                        shared,
                        last,
                        None,
                        &[],
                        None,
                    ),
                    3 => {
                        rows[2].event = Event::Add(first.candidate);
                        evaluate_at(
                            start,
                            &mut local,
                            sub,
                            source,
                            shared,
                            last,
                            Some(seal),
                            &rows,
                            Some(n + 4),
                        )
                    }
                    _ => unreachable!(),
                };
                if answer == Result141::New {
                    assert!(pending.remove(&key));
                }
                if kind != 0 {
                    expected.push(key);
                }
                assert_eq!(pending.iter().copied().collect::<Vec<_>>(), expected);
                assert!(live.live.committed.is_none());
                if index + 1 == length {
                    assert_eq!(kind, 0);
                    assert_eq!(answer, Result141::New);
                    assert!(local.live.committed.is_some()); // latest-only fault
                }
            }
            if pending.len() == 2 {
                delayed143::test_one(
                    base, sub, source, mid, restored, first, clean, &pending, pattern,
                );
            }
            let allowed =
                pending.is_empty() && commit140(&mut live, snapshot, sub, source, last, last);
            assert_eq!(allowed, pattern == 0);
            assert_eq!(live.live.committed.is_some(), allowed);
            assert_eq!(live.seq, base.seq + u64::from(allowed));
            assert!(live.live.lists.1[0].key == base.live.lists.1[0].key);
            let ids = pending
                .iter()
                .map(|(v, _)| v.to_string())
                .collect::<Vec<_>>()
                .join("|");
            let earlier = (0..length - 1)
                .map(|k| ["clean", "gap", "absent", "unreflected"][(pattern >> (2 * k)) & 3])
                .collect::<Vec<_>>()
                .join("|");
            println!(
                "CYC142,{},{length},{earlier},{ids},true,{allowed}",
                source.target
            );
            cases += 1;
        }
    }
    assert_eq!(cases, 20);
}

#[path = "delayed143.rs"]
mod delayed143;
