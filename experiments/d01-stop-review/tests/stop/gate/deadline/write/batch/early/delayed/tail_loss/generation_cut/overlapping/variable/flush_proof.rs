use super::universal::{Proof, prove};
use super::*;

// Per-span proof only after the independent admission and terminal checks.
// "durable" contains actual persistence witnesses through the successful
// FLUSH completion, including eligible newer writes outside its frontier.
struct CutProof {
    frontier: u8,
    terminal: u8,
    flush_ok: bool,
    persistence_complete: bool,
    durable: Vec<EffectSpan>,
}

#[derive(Debug, PartialEq)]
enum Result25 {
    Hold,
    Covered,
    Gap(Range<usize>, Ticket, Vec<Ticket>),
}
fn evaluate(e: &Evidence, c: &CutProof) -> Result25 {
    use Result25::*;
    if !c.flush_ok
        || !c.persistence_complete
        || c.frontier & !7 != 0
        || c.terminal & !7 != 0
        || c.frontier & !c.terminal != 0
        || attribute(e).is_none()
    {
        return Hold;
    }
    let mut cuts = vec![0, SIZE];
    for EffectSpan(t, r) in e.effects.iter().chain(&c.durable) {
        if id(*t).is_none() || !valid(r) {
            return Hold;
        }
        cuts.extend([r.start, r.end]);
    }
    for Earlier(_, _, r) in &e.order {
        cuts.extend([r.start, r.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut verdict = Covered;
    for pair in cuts.windows(2) {
        let span = pair[0]..pair[1];
        let mask = |records: &[EffectSpan]| {
            records
                .iter()
                .filter(|x| covers(&x.1, &span))
                .fold(0u8, |m, x| m | (1 << id(x.0).unwrap()))
        };
        let active = mask(&e.effects);
        let mut later = [0; 3];
        for Earlier(a, b, r) in &e.order {
            if covers(r, &span) {
                later[id(*a).unwrap()] |= 1 << id(*b).unwrap();
            }
        }
        match prove(active, active & c.frontier, mask(&c.durable), later) {
            None => return Hold,
            Some(Proof::Counterexample { missing, order }) if verdict == Covered => {
                verdict = Gap(
                    span,
                    OWNERS[missing],
                    order
                        .into_iter()
                        .filter_map(|i| OWNERS.get(i).copied())
                        .collect(),
                );
            }
            _ => {}
        }
    }
    verdict
}

#[test]
fn a_single_ambiguous_byte_can_hold_the_whole_flush() {
    use Result25::*;
    let mut e = sample(&[0..800, 200..SIZE, 400..600]);
    e.order = vec![
        prior(0, 1, 200..350),
        prior(0, 2, 400..600),
        prior(1, 2, 400..600),
        prior(1, 0, 650..800),
    ];
    assert!(attribute(&e).unwrap().iter().any(|(_, x)| *x == Unknown));
    let mut c = CutProof {
        frontier: 7,
        terminal: 7,
        flush_ok: true,
        persistence_complete: true,
        durable: vec![
            EffectSpan(OWNERS[0], 0..200),
            EffectSpan(OWNERS[0], 350..399),
            EffectSpan(OWNERS[0], 600..800),
            EffectSpan(OWNERS[1], 200..400),
            EffectSpan(OWNERS[1], 600..650),
            EffectSpan(OWNERS[1], 800..SIZE),
            EffectSpan(OWNERS[2], 400..600),
        ],
    };
    assert_eq!(
        evaluate(&e, &c),
        Gap(399..400, OWNERS[0], vec![OWNERS[1], OWNERS[0]])
    );
    c.durable.push(EffectSpan(OWNERS[0], 399..400));
    assert_eq!(evaluate(&e, &c), Covered);
    c.durable.pop();
    e.order.push(prior(0, 1, 399..400));
    assert_eq!(evaluate(&e, &c), Covered);
    c.terminal = 3;
    assert_eq!(evaluate(&e, &c), Hold);
    c.terminal = 7;
    c.flush_ok = false;
    assert_eq!(evaluate(&e, &c), Hold);
    c.flush_ok = true;
    c.persistence_complete = false;
    assert_eq!(evaluate(&e, &c), Hold);
    c.persistence_complete = true;
    e.loss = true;
    assert_eq!(evaluate(&e, &c), Hold);
    e.loss = false;
    e.order.push(prior(1, 0, 399..400));
    assert_eq!(evaluate(&e, &c), Hold);
}

#[test]
fn later_writes_cover_only_with_a_guaranteed_later_version() {
    use Result25::*;
    let mut e = sample(&[0..10, 0..10, 0..10]);
    e.order = vec![prior(0, 1, 0..10)];
    let mut c = CutProof {
        frontier: 4,
        terminal: 4,
        flush_ok: true,
        persistence_complete: true,
        durable: vec![EffectSpan(OWNERS[1], 0..10)],
    };
    assert_eq!(evaluate(&e, &c), Gap(0..10, OWNERS[2], OWNERS.to_vec()));
    e.order.push(prior(2, 1, 0..10));
    assert_eq!(evaluate(&e, &c), Covered);
    c.durable.push(EffectSpan(OWNERS[1], 10..11));
    assert_eq!(evaluate(&e, &c), Hold);
}

mod indivisible;
