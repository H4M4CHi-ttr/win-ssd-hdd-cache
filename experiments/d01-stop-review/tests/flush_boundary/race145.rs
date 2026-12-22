//! Two writers. Keep the actual received rows with the pending set,
//! including records that do not suffice to resolve a period.
use super::*;
#[derive(Clone)]
struct Ledger145 {
    pending: BTreeSet<Period>,
    received: BTreeMap<Period, Vec<Row>>,
}
fn equal(x: &[Row], y: &[Row]) -> bool {
    x.len() == y.len()
        && x.iter()
            .zip(y)
            .all(|(a, b)| a.n == b.n && event_eq(a.event, b.event))
}
pub(super) fn audit(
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
    let clears = |i: usize| (pattern >> (2 * i)) & 3 != 3;
    let prepare = |state: &Ledger145, i: usize| {
        let mut next = state.clone();
        let d = &data[i];
        let prior = next
            .received
            .get(&d.key)
            .map_or(d.existing.as_slice(), Vec::as_slice);
        let merged = merge(prior, &d.incoming).unwrap();
        deliver(
            &mut next.pending,
            base,
            sub,
            source,
            mid,
            restored,
            d.key,
            d.seal,
            prior,
            &d.incoming,
        );
        next.received.insert(d.key, merged);
        next
    };
    epoch149::check(base, sub, source, mid, restored, pending, data, pattern);
    reverse148::check(base, sub, source, mid, restored, pending, data, pattern);
    split147::check(base, sub, source, mid, restored, pending, data, pattern);
    resume146::check(base, sub, source, restored, pending, data, pattern, prepare);
    let mut totals = [0usize; 6];
    for mask in 0u16..256 {
        if mask.count_ones() != 4 {
            continue;
        }
        let mut gate = base;
        let mut live = Ledger145 {
            pending: pending.clone(),
            received: BTreeMap::new(),
        };
        let mut blind = live.clone();
        let mut version = 0;
        let mut copies = [None, None];
        let mut naive = [None, None];
        let mut votes = [None, None];
        let mut step = [0usize; 2];
        let mut commits = 0;
        let mut unchecked = 0;
        let mut rejected = 0;
        let mut expected = pending.clone();
        for t in 0..8 {
            let i = ((mask >> t) & 1) as usize;
            let j = 1 - i;
            match step[i] {
                0 => {
                    copies[i] = Some((version, prepare(&live, i)));
                    naive[i] = Some(prepare(&blind, i));
                }
                1 => {
                    blind = naive[i].take().unwrap();
                    let (rev, image) = copies[i].take().unwrap();
                    if !install_at_revision(&mut version, &mut live, rev, image) {
                        rejected += 1;
                        let cur = version;
                        let retry = prepare(&live, i);
                        assert!(install_at_revision(&mut version, &mut live, cur, retry));
                    }
                    if clears(i) {
                        expected.remove(&data[i].key);
                    }
                }
                2 => {
                    if live.pending.is_empty() && gate.live.committed.is_none() {
                        votes[i] = Some((version, gate.capture().unwrap()));
                    }
                }
                3 => {
                    if let Some((rev, snap)) = votes[i].take() {
                        // Fault control: both would act on a saved yes.
                        unchecked += 1;
                        if rev == version
                            && live.pending.is_empty()
                            && commit140(&mut gate, snap, sub, source, active, active)
                        {
                            commits += 1;
                        }
                    }
                }
                _ => unreachable!(),
            }
            step[i] += 1;
            assert_eq!(live.pending, expected);
            assert_eq!(commits, usize::from(gate.live.committed.is_some()));
            assert_eq!(gate.seq, base.seq + commits as u64);
            if !expected.is_empty() {
                assert_eq!(commits, 0);
            }
            for k in [i, j] {
                let d = &data[k];
                let rec = live.received.get(&d.key);
                assert_eq!(rec.is_some(), step[k] >= 2);
                if let Some(rows) = rec {
                    let reference = merge(&d.existing, &d.incoming).unwrap();
                    assert!(equal(rows, &reference));
                    assert!(d.incoming.iter().all(|r| {
                        rows.iter()
                            .any(|v| r.n == v.n && event_eq(r.event, v.event))
                    }));
                }
            }
        }
        assert_eq!(version, 2);
        assert_eq!(live.received.len(), 2);
        assert_eq!(commits, usize::from(clears(0) && clears(1)));
        let lost = blind.received.len() != 2;
        assert_eq!(rejected, usize::from(lost));
        for (v, x) in totals.iter_mut().zip([
            1,
            usize::from(lost),
            usize::from(blind.pending != expected),
            usize::from(unchecked > 1),
            commits,
            usize::from(!expected.is_empty()),
        ]) {
            *v += x;
        }
        println!(
            "RAC145,{},{pattern},{mask:08b},{lost},{},{unchecked},{rejected},{commits},{}",
            source.target,
            blind.pending != expected,
            expected.len()
        );
    }
    assert_eq!(totals[0], 70);
    println!(
        "SUM145 source={} pattern={pattern} {totals:?}",
        source.target
    );
}

#[path = "resume146.rs"]
mod resume146;

#[path = "split147.rs"]
mod split147;

#[path = "reverse148.rs"]
mod reverse148;

#[path = "epoch149.rs"]
mod epoch149;
