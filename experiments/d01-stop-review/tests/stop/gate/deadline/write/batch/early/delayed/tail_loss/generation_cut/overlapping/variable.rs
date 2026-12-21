//! Bounded, synthetic effect provenance. Relative half-open byte intervals.
//! A relation is valid on its own interval only, never via completion order.
use super::*;
use Winner::*;
use std::ops::Range;

#[derive(Clone)]
struct EffectSpan(Ticket, Range<usize>);
#[derive(Clone)]
struct Earlier(Ticket, Ticket, Range<usize>);
struct Evidence {
    session: u64,
    base: u64,
    closed: Option<usize>,
    loss: bool,
    effects: Vec<EffectSpan>,
    order: Vec<Earlier>,
}
fn sample(ranges: &[Range<usize>]) -> Evidence {
    assert!(ranges.len() <= OWNERS.len());
    Evidence {
        session: SESSION,
        base: BASE,
        closed: Some(ranges.len()),
        loss: false,
        effects: ranges
            .iter()
            .enumerate()
            .map(|(i, r)| EffectSpan(OWNERS[i], r.clone()))
            .collect(),
        order: vec![],
    }
}
fn prior(i: usize, j: usize, r: Range<usize>) -> Earlier {
    Earlier(OWNERS[i], OWNERS[j], r)
}
fn id(t: Ticket) -> Option<usize> {
    OWNERS.iter().position(|&k| k == t)
}
fn valid(r: &Range<usize>) -> bool {
    r.start < r.end && r.end <= SIZE
}
fn covers(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start <= b.start && a.end >= b.end
}
type Map = Vec<(Range<usize>, Winner)>;

// For each elementary interval a unique maximal writer in an acyclic
// partial order suffices. Cycles are invalid evidence, not missing order.
fn attribute(e: &Evidence) -> Option<Map> {
    if e.session != SESSION || e.base != BASE || e.loss || e.closed != Some(e.effects.len()) {
        return None;
    }
    let mut cuts = vec![0, SIZE];
    for (i, EffectSpan(t, r)) in e.effects.iter().enumerate() {
        id(*t)?;
        if !valid(r)
            || e.effects[..i]
                .iter()
                .any(|EffectSpan(other, s)| other == t && s.start < r.end && r.start < s.end)
        {
            return None;
        }
        cuts.extend([r.start, r.end]);
    }
    for Earlier(a, b, r) in &e.order {
        if a == b || !valid(r) {
            return None;
        }
        id(*a)?;
        id(*b)?;
        cuts.extend([r.start, r.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut result: Map = vec![];
    for pair in cuts.windows(2) {
        let span = pair[0]..pair[1];
        let mut active = 0u8;
        for EffectSpan(t, r) in &e.effects {
            if covers(r, &span) {
                active |= 1 << id(*t)?;
            }
        }
        let mut later = [0u8; 3];
        for Earlier(a, b, r) in &e.order {
            if !covers(r, &span) {
                continue;
            }
            let (a, b) = (id(*a)?, id(*b)?);
            if active & (1 << a) == 0 || active & (1 << b) == 0 {
                return None;
            }
            later[a] |= 1 << b;
        }
        for k in 0..3 {
            for i in 0..3 {
                if later[i] & (1 << k) != 0 {
                    later[i] |= later[k];
                }
            }
        }
        let mut maxima = active;
        for (i, &edges) in later.iter().enumerate() {
            if edges & (1 << i) != 0 {
                return None;
            }
            if edges != 0 {
                maxima &= !(1 << i);
            }
        }
        let winner = match maxima.count_ones() {
            0 => Unwritten,
            1 => Known(maxima.trailing_zeros() as usize),
            _ => Unknown,
        };
        if let Some((previous, w)) = result.last_mut() {
            if *w == winner {
                previous.end = span.end;
                continue;
            }
        }
        result.push((span, winner));
    }
    Some(result)
}

#[test]
fn conflict_is_local() {
    let e = sample(&[100..700, 699..900]);
    assert_eq!(
        attribute(&e).unwrap(),
        vec![
            (0..100, Unwritten),
            (100..699, Known(0)),
            (699..700, Unknown),
            (700..900, Known(1)),
            (900..SIZE, Unwritten)
        ]
    );
    let adjacent = sample(&[0..699, 699..SIZE]);
    assert_eq!(
        attribute(&adjacent).unwrap(),
        vec![(0..699, Known(0)), (699..SIZE, Known(1))]
    );
}

#[test]
fn evidence_stops_at_its_last_byte() {
    let mut e = sample(&[0..800, 200..SIZE, 400..600]);
    e.order = vec![
        prior(0, 1, 200..350),
        prior(0, 2, 400..600),
        prior(1, 2, 400..600),
        prior(1, 0, 650..800),
    ];
    let expected = vec![
        (0..200, Known(0)),
        (200..350, Known(1)),
        (350..400, Unknown),
        (400..600, Known(2)),
        (600..650, Unknown),
        (650..800, Known(0)),
        (800..SIZE, Known(1)),
    ];
    assert_eq!(attribute(&e).unwrap(), expected);
    e.effects.reverse();
    e.order.reverse();
    assert_eq!(attribute(&e).unwrap(), expected);
    check_bytes(&e, &expected, SIZE);
}

// Independent byte oracle: enumerate every possible local application order.
// It has no access to interval boundaries, the graph, or its maximal elements.
fn check_bytes(e: &Evidence, observed: &Map, len: usize) {
    const PERMS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    assert_eq!(observed.first().unwrap().0.start, 0);
    assert_eq!(observed.last().unwrap().0.end, SIZE);
    assert!(observed.iter().all(|(r, _)| !r.is_empty()));
    assert!(
        observed
            .windows(2)
            .all(|w| w[0].0.end == w[1].0.start && w[0].1 != w[1].1)
    );
    for p in 0..len {
        let mut possible = [false; 3];
        for perm in PERMS {
            let position = |who: Ticket| perm.iter().position(|&x| OWNERS[x] == who).unwrap();
            if e.order
                .iter()
                .any(|Earlier(a, b, r)| r.contains(&p) && position(*a) >= position(*b))
            {
                continue;
            }
            let mut last = None;
            for x in perm {
                if e.effects
                    .iter()
                    .any(|EffectSpan(k, r)| *k == OWNERS[x] && r.contains(&p))
                {
                    last = Some(x);
                }
            }
            if let Some(x) = last {
                possible[x] = true;
            }
        }
        let expected = match possible.iter().filter(|&&v| v).count() {
            0 => Unwritten,
            1 => Known(possible.iter().position(|&v| v).unwrap()),
            _ => Unknown,
        };
        assert_eq!(
            observed.iter().find(|(r, _)| r.contains(&p)).unwrap().1,
            expected,
            "byte {p}"
        );
    }
}

#[test]
fn small_interval_exhaustion() {
    let ranges: Vec<_> = (0..4)
        .flat_map(|a| (a + 1..=4).map(move |b| a..b))
        .collect();
    let mut trials = 0;
    for a in &ranges {
        for b in &ranges {
            for c in &ranges {
                let spans = [a.clone(), b.clone(), c.clone()];
                for mask in 0..8 {
                    let mut e = sample(&spans);
                    for (bit, (i, j)) in [(0, 1), (1, 2), (0, 2)].into_iter().enumerate() {
                        let r = spans[i].start.max(spans[j].start)..spans[i].end.min(spans[j].end);
                        if mask & (1 << bit) != 0 && !r.is_empty() {
                            e.order.push(prior(i, j, r));
                        }
                    }
                    check_bytes(&e, &attribute(&e).unwrap(), 5);
                    trials += 1;
                }
            }
        }
    }
    assert_eq!(trials, 8000);
}

#[test]
fn bad_scope_cannot_be_downgraded_to_a_local_gap() {
    for n in 0..11 {
        let mut e = sample(&[10..60, 20..90, 30..100]);
        match n {
            0 => e.loss = true,
            1 => e.closed = None,
            2 => e.closed = Some(2),
            3 => e.session += 1,
            4 => e.base += 1,
            5 => e.effects[0].0.epoch += 1,
            6 => e.effects[0].1 = 0..SIZE + 1,
            7 => e.effects[1].1 = 30..30,
            8 => e.order.push(prior(0, 1, 19..40)),
            9 => {
                e.order = vec![
                    prior(0, 1, 30..40),
                    prior(1, 2, 30..40),
                    prior(2, 0, 39..41),
                ]
            }
            _ => {
                e.effects.push(e.effects[0].clone());
                e.closed = Some(4);
            }
        }
        assert!(attribute(&e).is_none(), "case {n}");
    }
}

#[test]
fn scaled_fixture_matches_replay_boundaries() {
    let mut e = sample(&[0..8, 2..10, 4..6]);
    e.order = vec![
        prior(0, 1, 2..3),
        prior(0, 2, 4..6),
        prior(1, 2, 4..6),
        prior(1, 0, 7..8),
    ];
    let map = attribute(&e).unwrap();
    assert_eq!(
        map,
        vec![
            (0..2, Known(0)),
            (2..3, Known(1)),
            (3..4, Unknown),
            (4..6, Known(2)),
            (6..7, Unknown),
            (7..8, Known(0)),
            (8..10, Known(1)),
            (10..SIZE, Unwritten)
        ]
    );
    check_bytes(&e, &map, SIZE);
}

mod flush_proof;
mod universal;
