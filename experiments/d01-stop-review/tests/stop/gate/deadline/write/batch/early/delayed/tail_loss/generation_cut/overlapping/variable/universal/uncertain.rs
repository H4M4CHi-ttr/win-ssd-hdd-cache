//! Fixed observed effects: A and X both covered two bytes. Either may
//! have applied in one event or as two independent byte-sized fragments.
//! The same local ordering constraints, parent frontier and persistence
//! witnesses must be used under both hypotheses.
use super::{Proof, Segment, atomic, mixed::Input, prove};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Finding {
    Covered,
    Gap(usize),
    Unresolved,
}
use Finding::*;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Comparison {
    pub whole: Finding,
    pub split: Finding,
}
impl Comparison {
    pub(crate) fn confirmed(self) -> bool {
        self.whole == Covered && self.split == Covered
    }
}

fn classify(result: Option<(Proof, Option<usize>)>) -> Finding {
    match result {
        Some((Proof::Covered, None)) => Covered,
        Some((Proof::Counterexample { .. }, Some(i))) => Gap(i),
        _ => Unresolved,
    }
}

pub(crate) fn compare(
    a_split: bool,
    parents: u8,
    terminal: u8,
    persisted: [u8; 2],
    before_x: [Option<bool>; 2],
) -> Comparison {
    if parents & !3 != 0
        || terminal & !3 != 0
        || parents & !terminal != 0
        || persisted.iter().any(|&m| m & !3 != 0)
    {
        return Comparison {
            whole: Unresolved,
            split: Unresolved,
        };
    }
    let per_byte: [Segment; 2] = std::array::from_fn(|i| {
        let later = match before_x[i] {
            None => [0; 3],
            Some(true) => [2, 0, 0],
            Some(false) => [0, 1, 0],
        };
        Segment {
            active: 3,
            durable: persisted[i],
            later,
        }
    });
    if a_split {
        let whole = classify(Input::fixture(parents, persisted, before_x).decide());
        // Four independent transfers, disjoint pairs. No cross-byte edge.
        let mut split = Covered;
        for (i, s) in per_byte.iter().enumerate() {
            match prove(s.active, parents, s.durable, s.later) {
                Some(Proof::Covered) => {}
                Some(Proof::Counterexample { .. }) => {
                    split = Gap(i);
                    break;
                }
                None => {
                    split = Unresolved;
                    break;
                }
            }
        }
        Comparison { whole, split }
    } else {
        let whole = classify(atomic(&per_byte, parents));
        // Swap roles for the mixed fixture: X now has two local fragments;
        // A is a single transfer shared by the two intervals.
        let swap = |mask: u8| ((mask & 1) << 1) | ((mask & 2) >> 1);
        let split = classify(
            Input::fixture(
                swap(parents),
                persisted.map(swap),
                before_x.map(|relation| relation.map(|earlier| !earlier)),
            )
            .decide(),
        );
        Comparison { whole, split }
    }
}

#[test]
fn one_sided_counterexample_prevents_confirmation() {
    let r = compare(false, 3, 3, [2, 2], [Some(true), None]);
    assert_eq!(r.whole, Covered);
    assert_eq!(r.split, Gap(1));
    assert!(!r.confirmed());
    let valid = compare(false, 3, 3, [2, 3], [Some(true), None]);
    assert!(valid.confirmed());
}

#[test]
fn inconsistent_or_missing_evidence_is_not_vacuous_success() {
    let r = compare(false, 3, 3, [2, 1], [Some(true), Some(false)]);
    assert_eq!(r.whole, Unresolved);
    assert_eq!(r.split, Covered);
    assert!(!r.confirmed());
    for (front, end, masks) in [
        (3, 1, [3, 3]),
        (3, 2, [3, 3]),
        (4, 3, [3, 3]),
        (3, 3, [3, 4]),
    ] {
        let r = compare(false, front, end, masks, [None, None]);
        assert_eq!(r.whole, Unresolved);
        assert_eq!(r.split, Unresolved);
        assert!(!r.confirmed());
    }
}
