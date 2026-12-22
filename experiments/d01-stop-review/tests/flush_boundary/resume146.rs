use super::*;

pub(super) fn check(
    base: Gate<'_>,
    sub: Submission,
    source: Ticket,
    restored: Mapping,
    pending: &BTreeSet<Period>,
    data: &[Delivery],
    pattern: usize,
    prepare: impl Fn(&Ledger145, usize) -> Ledger145,
) {
    let (a, b) = restored.proof.unwrap();
    let active = version(a, b, 13);
    for first in 0..2 {
        // Only the installed image survives the synthetic worker stop.
        let (mut rev, mut ledger) = {
            let mut state = Ledger145 {
                pending: pending.clone(),
                received: BTreeMap::new(),
            };
            let mut seq = 0;
            let image = prepare(&state, first);
            assert!(install_at_revision(&mut seq, &mut state, 0, image));
            (seq, state)
        };
        let mut gate = base;
        let mut applied = [0usize; 2];
        let mut commits = 0;
        let second = 1 - first;
        // Replay the saved message, then the other one, then both duplicates.
        for (step, i) in [first, second, first, second].into_iter().enumerate() {
            let d = &data[i];
            let rows = merge(&d.existing, &d.incoming).unwrap();
            if let Some(saved) = ledger.received.get(&d.key) {
                assert!(equal(saved, &rows));
            } else {
                let snapshot = rev;
                let next = prepare(&ledger, i);
                assert!(install_at_revision(&mut rev, &mut ledger, snapshot, next));
                applied[i] += 1;
            }
            if ledger.pending.is_empty() && gate.live.committed.is_none() {
                let snap = gate.capture().unwrap();
                assert!(commit140(&mut gate, snap, sub, source, active, active));
                commits += 1;
            }
            let mut expected = pending.clone();
            for (k, msg) in data.iter().enumerate() {
                let delivered = k == first || step > 0;
                let saved = ledger.received.get(&msg.key);
                assert_eq!(saved.is_some(), delivered);
                if let Some(record) = saved {
                    assert!(equal(record, &merge(&msg.existing, &msg.incoming).unwrap()));
                    if ((pattern >> (2 * k)) & 3) != 3 {
                        expected.remove(&msg.key);
                    }
                }
            }
            assert_eq!(ledger.pending, expected);
            assert_eq!(rev, 1 + u64::from(step > 0));
            assert_eq!(applied[first], 0);
            assert_eq!(applied[second], usize::from(step > 0));
            assert_eq!(commits, usize::from(expected.is_empty()));
            assert_eq!(gate.seq, base.seq + commits as u64);
            assert_eq!(gate.live.committed.is_some(), expected.is_empty());
        }
        println!(
            "RES146,{},{pattern},{first},{},{},{commits},{},{}",
            source.target,
            applied[first],
            applied[second],
            ledger.pending.contains(&data[0].key),
            ledger.pending.contains(&data[1].key)
        );
    }
}
