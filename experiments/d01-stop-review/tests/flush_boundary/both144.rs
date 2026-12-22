//! Reuse the two independent late-delivery fixtures from 143.
use super::*;

pub(super) struct Delivery {
    pub key: Period,
    pub seal: Seal,
    pub existing: Vec<Row>,
    pub incoming: Vec<Row>,
}
pub(super) fn check(
    base: Gate<'_>,
    sub: Submission,
    source: Ticket,
    mid: Mapping,
    restored: Mapping,
    pending: &BTreeSet<Period>,
    data: &[Delivery],
    pattern: usize,
) {
    let (a, b) = restored.proof.unwrap();
    let active = version(a, b, 13);
    let kind = |i: usize| (pattern >> (2 * i)) & 3;
    let label = |i| ["clean", "gap", "absent", "unreflected"][kind(i)];
    race145::audit(base, sub, source, mid, restored, pending, data, pattern);
    let mut reference = None;
    for order in [[0, 1], [1, 0]] {
        let mut gate = base;
        let saved = gate.capture().unwrap();
        let mut work = pending.clone();
        let mut count = 0;
        let mut after_first = 0;
        // Re-deliver the first message both before and after the second.
        for (step, i) in [order[0], order[0], order[1], order[1], order[0]]
            .into_iter()
            .enumerate()
        {
            let message = &data[i];
            let removed = deliver(
                &mut work,
                base,
                sub,
                source,
                mid,
                restored,
                message.key,
                message.seal,
                &message.existing,
                &message.incoming,
            );
            assert_eq!(removed, (step == 0 || step == 2) && kind(i) != 3);
            let mut expected = pending.clone();
            if kind(order[0]) != 3 {
                expected.remove(&data[order[0]].key);
            }
            if step >= 2 && kind(order[1]) != 3 {
                expected.remove(&data[order[1]].key);
            }
            assert_eq!(work, expected);
            let committed =
                work.is_empty() && commit140(&mut gate, saved, sub, source, active, active);
            assert_eq!(committed, step == 2 && kind(0) != 3 && kind(1) != 3);
            count += usize::from(committed);
            if step == 0 {
                after_first = work.len();
            }
            if step < 2 {
                assert!(gate.live.committed.is_none() && !work.is_empty());
            }
            assert_eq!(gate.seq, base.seq + count as u64);
        }
        // A fresh capture must not authorize a second commit either.
        let fresh = gate.capture().unwrap();
        assert!(!(work.is_empty() && commit140(&mut gate, fresh, sub, source, active, active)));
        assert_eq!(count, usize::from(work.is_empty()));
        assert!(gate.live.committed == if count == 1 { sub.original } else { None });
        let outcome = (work.clone(), count, gate.seq);
        if let Some(ref first) = reference {
            assert_eq!(first, &outcome);
        }
        reference = Some(outcome);
        println!(
            "BTH144,{},{},{},{},{},{after_first},{},{count}",
            source.target,
            label(0),
            label(1),
            data[order[0]].key.0,
            data[order[1]].key.0,
            work.iter()
                .map(|v| v.0.to_string())
                .collect::<Vec<_>>()
                .join("|")
        );
    }
}

#[path = "race145.rs"]
mod race145;
