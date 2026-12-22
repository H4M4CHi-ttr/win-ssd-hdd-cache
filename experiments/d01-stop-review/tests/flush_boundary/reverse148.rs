use super::*;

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
    for first in 0..2 {
        let d = &data[first];
        let other = &data[1 - first];
        let mut persisted = pending.clone();
        // Stop only if a real removal was possible before loss of the record.
        if !deliver(
            &mut persisted,
            base,
            sub,
            source,
            mid,
            restored,
            d.key,
            d.seal,
            &d.existing,
            &d.incoming,
        ) {
            assert_eq!((pattern >> (2 * first)) & 3, 3);
            continue;
        }
        assert_eq!(persisted, BTreeSet::from([other.key]));
        let other_ok = ((pattern >> (2 * (1 - first))) & 3) != 3;
        for mode in ["intact", "missing", "partial", "no_inventory"] {
            let inventory = (mode != "no_inventory").then_some(pending);
            let rows = match mode {
                "intact" => merge(&d.existing, &d.incoming).unwrap(),
                "partial" => merge(&d.existing, &d.incoming)
                    .unwrap()
                    .into_iter()
                    .skip(1)
                    .collect(),
                _ => Vec::new(),
            };
            let mut gate = base;
            let mut commits = 0;
            let mut blind = persisted.clone();
            // Unknown inventory is a global hold. Never reconstruct it from fixtures.
            let mut rebuilt = inventory.cloned();
            if let Some(held) = rebuilt.as_mut() {
                held.extend(&persisted);
                if !rows.is_empty() {
                    deliver(
                        held,
                        base,
                        sub,
                        source,
                        mid,
                        restored,
                        d.key,
                        d.seal,
                        &[],
                        &rows,
                    );
                }
                assert_eq!(held.contains(&d.key), mode != "intact");
                assert!(held.contains(&other.key));
            }
            for _ in 0..2 {
                for held in rebuilt.iter_mut().chain(std::iter::once(&mut blind)) {
                    deliver(
                        held,
                        base,
                        sub,
                        source,
                        mid,
                        restored,
                        other.key,
                        other.seal,
                        &other.existing,
                        &other.incoming,
                    );
                }
                if rebuilt.as_ref().is_some_and(|h| h.is_empty()) && gate.live.committed.is_none() {
                    let snap = gate.capture().unwrap();
                    assert!(commit140(&mut gate, snap, sub, source, active, active));
                    commits += 1;
                }
                if let Some(held) = &rebuilt {
                    assert_eq!(held.contains(&d.key), mode != "intact");
                    assert_eq!(held.contains(&other.key), !other_ok);
                } else {
                    assert_eq!(mode, "no_inventory");
                }
                assert_eq!(commits, usize::from(mode == "intact" && other_ok));
                assert_eq!(gate.seq, base.seq + commits as u64);
                assert_eq!(blind.is_empty(), other_ok);
            }
            let remain = rebuilt.map_or("unknown".to_owned(), |h| h.len().to_string());
            println!(
                "REV148,{},{pattern},{first},{mode},{commits},{remain},{}",
                source.target,
                blind.is_empty() && commits == 0
            );
        }
    }
}
