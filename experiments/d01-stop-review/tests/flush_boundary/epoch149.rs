//! Snapshot epochs are independent of period IDs. Identical payloads can recur.
//! Only the test oracle knows which epoch is actually current.
use super::*;

fn eligible(inventory: u64, proof: u64, witness: Option<u64>) -> bool {
    inventory == proof && witness == Some(inventory)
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
    let good = (pattern & 3) != 3 && ((pattern >> 2) & 3) != 3;
    let replay = |inventory: &BTreeSet<Period>, records: &[Delivery]| {
        let mut held = inventory.clone();
        for d in records {
            deliver(
                &mut held,
                base,
                sub,
                source,
                mid,
                restored,
                d.key,
                d.seal,
                &d.existing,
                &d.incoming,
            );
        }
        held.is_empty()
    };
    // Same scopes and identical event rows isolate generation mismatch from payload errors.
    for (ig, rg) in [(2, 2), (1, 2), (2, 1), (1, 1)] {
        let inventory = (ig, pending.clone());
        let records = (rg, data);
        let payload = replay(&inventory.1, records.1);
        assert_eq!(payload, good);
        let mutual = inventory.0 == records.0 && payload;
        for (label, witness) in [
            ("independent", Some(2)),
            ("absent", None),
            ("rolled", Some(1)),
        ] {
            let mut gate = base;
            let mut count = 0;
            for _ in 0..2 {
                if gate.live.committed.is_none()
                    && eligible(inventory.0, records.0, witness)
                    && replay(&inventory.1, records.1)
                {
                    let snap = gate.capture().unwrap();
                    assert!(commit140(&mut gate, snap, sub, source, active, active));
                    count += 1;
                }
            }
            let stale = ig != 2 || rg != 2;
            assert_eq!(
                count,
                usize::from(
                    good && matches!((ig, rg, label), (2, 2, "independent") | (1, 1, "rolled"))
                )
            );
            assert_eq!(gate.seq, base.seq + count as u64);
            if ig != rg {
                assert!(!mutual && count == 0);
            }
            if ig == 1 && rg == 1 && good {
                // At epoch 1 and after a joint rollback from 2, the observer sees the same tuple.
                let visible = (ig, rg, witness);
                let oracle = |current| ig == current && rg == current && payload;
                assert_ne!(oracle(1), oracle(2));
                assert_eq!(eligible(visible.0, visible.1, visible.2), label == "rolled");
            }
            println!(
                "GEN149,{},{pattern},{ig},{rg},{label},{payload},{mutual},{count},{}",
                source.target,
                stale && count != 0
            );
        }
    }
}
