//! Three consecutive intervals. A cut bit permits independent applications
//! on either side. No ordering follows from increasing offset or completion.
use super::uncertain::Finding::{self, *};
use super::{Proof, Segment, atomic};

#[derive(Clone, Copy)]
pub(crate) struct Evidence3 {
    pub parents: u8,
    pub terminal: u8,
    pub persisted: [u8; 3],
    pub before_x: [Option<bool>; 3],
}

impl Evidence3 {
    pub(crate) fn assess(self, a: u8, x: u8) -> Finding {
        if a > 3
            || x > 3
            || self.parents > 3
            || self.terminal > 3
            || self.parents & !self.terminal != 0
            || self.persisted.iter().any(|&v| v > 3)
        {
            return Unresolved;
        }
        let records: [Segment; 3] = std::array::from_fn(|i| Segment {
            active: 3,
            durable: self.persisted[i],
            later: match self.before_x[i] {
                None => [0; 3],
                Some(true) => [2, 0, 0],
                Some(false) => [0, 1, 0],
            },
        });
        // Two interval partitions. Adjacent bytes share the same pair
        // only while neither writer is split. The resulting groups form
        // a forest: crossing a cut introduces at least one new fragment.
        let mut start = 0;
        let mut verdict = Covered;
        for end in 1..=3 {
            if end == 3 || ((a | x) & (1 << (end - 1))) != 0 {
                match atomic(&records[start..end], self.parents) {
                    None => return Unresolved,
                    Some((Proof::Covered, None)) => {}
                    Some((Proof::Counterexample { .. }, Some(i))) => {
                        if verdict == Covered {
                            verdict = Gap(start + i);
                        }
                    }
                    _ => return Unresolved,
                }
                start = end;
            }
        }
        verdict
    }
    pub(crate) fn endpoints(self, a: u8) -> bool {
        self.assess(a, 0) == Covered && self.assess(a, 3) == Covered
    }
}

#[test]
fn left_and_right_groups_are_not_interchangeable() {
    let e = Evidence3 {
        parents: 3,
        terminal: 3,
        persisted: [2, 2, 2],
        before_x: [Some(true), None, Some(true)],
    };
    assert_eq!(e.assess(0, 0), Covered);
    assert_eq!(e.assess(0, 1), Covered);
    assert_eq!(e.assess(0, 2), Covered);
    assert_eq!(e.assess(0, 3), Gap(1));
    assert!(!e.endpoints(0));
    let left = Evidence3 {
        persisted: [2, 2, 3],
        before_x: [Some(true), None, None],
        ..e
    };
    assert_eq!(left.assess(0, 2), Covered);
    assert_eq!(left.assess(0, 1), Gap(1));
    assert!(!left.endpoints(0));
    let right = Evidence3 {
        persisted: [3, 2, 2],
        before_x: [None, None, Some(true)],
        ..e
    };
    assert_eq!(right.assess(0, 1), Covered);
    assert_eq!(right.assess(0, 2), Gap(1));
}

#[test]
fn incompatible_or_missing_evidence_is_not_accepted() {
    let e = Evidence3 {
        parents: 3,
        terminal: 3,
        persisted: [3; 3],
        before_x: [Some(true), Some(false), None],
    };
    assert_eq!(e.assess(0, 0), Unresolved);
    assert_eq!(e.assess(0, 3), Covered);
    assert!(!e.endpoints(0));
    assert_eq!(e.assess(0, 2), Unresolved);
    assert_eq!(e.assess(0, 1), Covered);
    assert!(!Evidence3 { terminal: 1, ..e }.endpoints(3));
}
