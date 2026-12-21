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
        let saved = &data[first];
        let other = &data[1 - first];
        let sufficient = |i: usize| ((pattern >> (2 * i)) & 3) != 3;
        for mode in ["intact", "gap", "conflict", "wrong_seal"] {
            // Only rows survived. No decision or pending update from the first worker.
            let mut rows = merge(&saved.existing, &saved.incoming).unwrap();
            let mut seal = saved.seal;
            match mode {
                "gap" => {
                    rows.remove(1);
                }
                "conflict" => {
                    let r = &rows[0];
                    rows.push(Row {
                        n: r.n,
                        event: if matches!(r.event, Event::Quiet) {
                            Event::Exit
                        } else {
                            Event::Quiet
                        },
                    });
                }
                "wrong_seal" => seal = other.seal,
                _ => {}
            }
            let mut gate = base;
            let mut held = pending.clone();
            assert_eq!(held.len(), 2);
            let mut commits = 0;
            let can_clear = mode == "intact" && sufficient(first);
            let mut cleared = 0;
            for step in 0..4 {
                let changed = if step == 2 {
                    deliver(
                        &mut held,
                        base,
                        sub,
                        source,
                        mid,
                        restored,
                        other.key,
                        other.seal,
                        &other.existing,
                        &other.incoming,
                    )
                } else {
                    deliver(
                        &mut held,
                        base,
                        sub,
                        source,
                        mid,
                        restored,
                        saved.key,
                        seal,
                        &[],
                        &rows,
                    )
                };
                if step != 2 {
                    cleared += usize::from(changed);
                }
                if held.is_empty() && gate.live.committed.is_none() {
                    let snap = gate.capture().unwrap();
                    assert!(commit140(&mut gate, snap, sub, source, active, active));
                    commits += 1;
                }
                assert_eq!(cleared, usize::from(can_clear));
                assert_eq!(held.contains(&saved.key), !can_clear);
                assert_eq!(
                    held.contains(&other.key),
                    step < 2 || !sufficient(1 - first)
                );
                assert_eq!(
                    commits,
                    usize::from(step >= 2 && can_clear && sufficient(1 - first))
                );
                assert_eq!(gate.seq, base.seq + commits as u64);
            }
            // Fault control: the presence of rows alone clears the stale first entry.
            let mut blind = pending.clone();
            if !rows.is_empty() {
                blind.remove(&saved.key);
            }
            deliver(
                &mut blind,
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
            let blind_false = blind.is_empty() && commits == 0;
            assert_eq!(blind_false, sufficient(1 - first) && !can_clear);
            println!(
                "SPL147,{},{pattern},{first},{mode},{cleared},{commits},{},{blind_false}",
                source.target,
                held.len()
            );
        }
    }
}
