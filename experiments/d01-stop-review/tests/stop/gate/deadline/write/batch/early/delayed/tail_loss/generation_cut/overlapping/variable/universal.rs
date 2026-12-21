//! One elementary span. Three writer bits. Edges mean actual application
//! before another application at that span. No ordering from completion time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Proof {
    Covered,
    Counterexample { missing: usize, order: [usize; 3] },
}

// Return a linear extension. Ignore inactive writers (sentinel 3 at the end).
fn extend(mut active: u8, later: [u8; 3]) -> Option<[usize; 3]> {
    let mut order = [3; 3];
    for slot in &mut order {
        if active == 0 {
            break;
        }
        let mut successors = 0;
        for (i, &edges) in later.iter().enumerate() {
            if active & (1 << i) != 0 {
                successors |= edges;
            }
        }
        let roots = active & !successors;
        if roots == 0 {
            return None;
        }
        *slot = roots.trailing_zeros() as usize;
        active &= !(1 << *slot);
    }
    Some(order)
}

// For each required effect, try placing ALL durable effects strictly before
// it. An acyclic extension witnesses a gap. The original order must be valid.
pub(crate) fn prove(active: u8, required: u8, durable: u8, later: [u8; 3]) -> Option<Proof> {
    if active & !7 != 0 || (required | durable) & !active != 0 {
        return None;
    }
    for (i, &edges) in later.iter().enumerate() {
        if edges & !active != 0 || (edges != 0 && active & (1 << i) == 0) {
            return None;
        }
    }
    extend(active, later)?;
    for i in 0..3 {
        if (required & !durable) & (1 << i) == 0 {
            continue;
        }
        let mut gap = later;
        for (d, edges) in gap.iter_mut().enumerate() {
            if durable & (1 << d) != 0 {
                *edges |= 1 << i;
            }
        }
        if let Some(order) = extend(active, gap) {
            return Some(Proof::Counterexample { missing: i, order });
        }
    }
    Some(Proof::Covered)
}

#[test]
fn one_bad_order_blocks_a_universal_claim() {
    // A before B. C was admitted before FLUSH, A and B after it.
    // Persisted B covers C in CAB and ACB, but does not cover C in ABC.
    assert_eq!(
        prove(7, 4, 2, [2, 0, 0]),
        Some(Proof::Counterexample {
            missing: 2,
            order: [0, 1, 2]
        })
    );
    assert_eq!(prove(7, 4, 2, [2, 0, 2]), Some(Proof::Covered));
    assert_eq!(prove(7, 7, 6, [2, 0, 0]), Some(Proof::Covered));
    assert_eq!(prove(7, 7, 7, [2, 4, 1]), None);
}

// Each bit identifies exactly one inseparable transfer, not an arbitrary
// parent request. Multiple segments can share the same transfer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Segment {
    pub active: u8,
    pub durable: u8,
    pub later: [u8; 3],
}

// None means inconsistent input. A counterexample includes a whole order,
// even for transfers with no bytes at the failing segment.
pub(crate) fn atomic(segments: &[Segment], frontier: u8) -> Option<(Proof, Option<usize>)> {
    if frontier & !7 != 0 {
        return None;
    }
    let mut all = 0;
    let mut graph = [0u8; 3];
    for s in segments {
        prove(s.active, 0, s.durable, s.later)?;
        all |= s.active;
        for (row, edges) in graph.iter_mut().zip(s.later) {
            *row |= edges;
        }
    }
    // Even if every byte has a durable copy, a global cycle is not proof.
    extend(all, graph)?;
    for (i, s) in segments.iter().enumerate() {
        let result = prove(all, s.active & frontier, s.durable, graph)?;
        if result != Proof::Covered {
            return Some((result, Some(i)));
        }
    }
    Some((Proof::Covered, None))
}

#[test]
fn recheck_all_orders_even_when_the_first_local_witness_is_impossible() {
    let right = Segment {
        active: 7,
        durable: 2,
        later: [0; 3],
    };
    let left = Segment {
        active: 7,
        durable: 7,
        later: [2, 0, 0],
    };
    // A is covered via B, but C can still follow B.
    assert_eq!(
        atomic(&[left, right], 7),
        Some((
            Proof::Counterexample {
                missing: 2,
                order: [0, 1, 2]
            },
            Some(1)
        ))
    );
    // B does not touch the right segment, yet the path A->B->C still matters.
    let bridge = Segment {
        later: [2, 4, 0],
        ..left
    };
    let tail = Segment {
        active: 5,
        durable: 4,
        later: [0; 3],
    };
    assert_eq!(atomic(&[bridge, tail], 7), Some((Proof::Covered, None)));
}

#[path = "universal/mixed.rs"]
pub(crate) mod mixed;

#[path = "universal/uncertain.rs"]
pub(crate) mod uncertain;

#[path = "universal/intermediate.rs"]
pub(crate) mod intermediate;

#[path = "universal/switch.rs"]
pub(crate) mod switch;
