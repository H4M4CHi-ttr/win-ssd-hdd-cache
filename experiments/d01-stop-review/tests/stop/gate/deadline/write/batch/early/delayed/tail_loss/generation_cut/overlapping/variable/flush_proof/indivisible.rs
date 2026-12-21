use super::super::universal::{Segment, atomic};
use super::Result25::{Covered, Gap, Hold};
use super::*;

// Positive evidence of a single atomic application per represented ticket
// must come from outside the interval reconstruction. Never infer it from
// a shared parent ID or from equal data.
fn global(e: &Evidence, c: &CutProof, indivisible: &[Ticket]) -> Result25 {
    if evaluate(e, c) == Hold || indivisible.len() != e.effects.len() {
        return Hold;
    }
    let mut seen = 0u8;
    let mut cuts = vec![0, SIZE];
    for EffectSpan(t, r) in &e.effects {
        let bit = 1u8 << id(*t).unwrap();
        if seen & bit != 0 || !indivisible.contains(t) {
            return Hold;
        }
        seen |= bit;
        cuts.extend([r.start, r.end]);
    }
    for EffectSpan(_, r) in &c.durable {
        cuts.extend([r.start, r.end]);
    }
    for Earlier(_, _, r) in &e.order {
        cuts.extend([r.start, r.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let segments: Vec<_> = cuts
        .windows(2)
        .map(|w| {
            let span = w[0]..w[1];
            let mask = |records: &[EffectSpan]| {
                records
                    .iter()
                    .filter(|x| covers(&x.1, &span))
                    .fold(0u8, |m, x| m | (1 << id(x.0).unwrap()))
            };
            let mut later = [0u8; 3];
            for Earlier(a, b, r) in &e.order {
                if covers(r, &span) {
                    later[id(*a).unwrap()] |= 1 << id(*b).unwrap();
                }
            }
            Segment {
                active: mask(&e.effects),
                durable: mask(&c.durable),
                later,
            }
        })
        .collect();
    match atomic(&segments, c.frontier) {
        Some((Proof::Covered, None)) => Covered,
        Some((Proof::Counterexample { missing, order }, Some(i))) => Gap(
            cuts[i]..cuts[i + 1],
            OWNERS[missing],
            order
                .into_iter()
                .filter_map(|x| OWNERS.get(x).copied())
                .collect(),
        ),
        _ => Hold,
    }
}
fn fixture() -> (Evidence, CutProof) {
    let mut e = sample(&[0..2, 0..2]);
    e.order = vec![prior(0, 1, 0..1)];
    let c = CutProof {
        frontier: 3,
        terminal: 3,
        flush_ok: true,
        persistence_complete: true,
        durable: vec![EffectSpan(OWNERS[1], 0..2)],
    };
    (e, c)
}

#[test]
fn local_gap_may_be_impossible() {
    let (e, c) = fixture();
    assert_eq!(
        evaluate(&e, &c),
        Gap(1..2, OWNERS[0], vec![OWNERS[1], OWNERS[0]])
    );
    assert_eq!(global(&e, &c, &OWNERS[..2]), Covered);
    assert_eq!(global(&e, &c, &OWNERS[..1]), Hold);
    assert_eq!(global(&e, &c, &[OWNERS[0], OWNERS[0]]), Hold);
    let mut wrong = OWNERS[1];
    wrong.epoch += 1;
    assert_eq!(global(&e, &c, &[OWNERS[0], wrong]), Hold);
}

#[test]
fn contradictory_local_successes_are_not_global_success() {
    let (mut e, mut c) = fixture();
    e.order.push(prior(1, 0, 1..2));
    c.durable = e.effects.clone();
    assert_eq!(evaluate(&e, &c), Covered);
    assert_eq!(global(&e, &c, &OWNERS[..2]), Hold);
}

#[test]
fn first_false_gap_does_not_hide_a_real_one_elsewhere() {
    let (mut e, mut c) = fixture();
    e.effects.push(EffectSpan(OWNERS[2], 1..3));
    e.closed = Some(3);
    c.terminal = 7;
    c.frontier = 7;
    c.durable.push(EffectSpan(OWNERS[2], 1..2));
    assert!(matches!(evaluate(&e,&c),Gap(r,_,_) if r==(1..2)));
    assert_eq!(
        global(&e, &c, &OWNERS),
        Gap(2..3, OWNERS[2], OWNERS.to_vec())
    );
    c.durable.push(EffectSpan(OWNERS[2], 2..3));
    assert_eq!(global(&e, &c, &OWNERS), Covered);
    e.loss = true;
    assert_eq!(global(&e, &c, &OWNERS), Hold);
}

#[test]
fn disjoint_fragments_of_one_parent_are_not_one_transfer() {
    let (mut e, c) = fixture();
    e.effects[0].1 = 0..1;
    e.effects.push(EffectSpan(OWNERS[0], 1..2));
    e.closed = Some(3);
    assert_eq!(global(&e, &c, &[OWNERS[0], OWNERS[1], OWNERS[0]]), Hold);
}
