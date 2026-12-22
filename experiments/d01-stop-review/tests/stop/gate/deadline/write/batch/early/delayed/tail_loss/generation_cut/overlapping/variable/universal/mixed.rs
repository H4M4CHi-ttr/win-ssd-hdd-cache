//! Closed fixture: A has children L [0,1) and R [1,2); B has a single
//! indivisible X [0,2). Application records are not parent completions.
use super::super::Ticket;
use super::{Proof, Segment, atomic};

// Deliberate child-number collision between different parents.
pub(crate) const L: Ticket = Ticket {
    parent: 7,
    child: 12,
    epoch: 1,
};
pub(crate) const R: Ticket = Ticket {
    parent: 7,
    child: 31,
    epoch: 0,
};
pub(crate) const X: Ticket = Ticket {
    parent: 8,
    child: 12,
    epoch: 1,
};
pub(crate) const IDS: [Ticket; 3] = [L, R, X];
#[derive(Clone, Copy)]
pub(crate) struct Input {
    // Only bit 0 (A) and bit 1 (B) are used for parent admission.
    pub parents: u8,
    // Separate proof that each identified child is one atomic effect.
    pub transfers: [Ticket; 3],
    pub terminal: u8,
    // Per byte: bit 0 for A's local child and bit 1 for X.
    pub persisted: [u8; 2],
    // None = unknown; true means the local child preceded X.
    pub before_x: [Option<bool>; 2],
}
impl Input {
    pub(crate) fn fixture(parents: u8, persisted: [u8; 2], before_x: [Option<bool>; 2]) -> Self {
        Self {
            parents,
            transfers: IDS,
            terminal: 7,
            persisted,
            before_x,
        }
    }
    pub(crate) fn decide(self) -> Option<(Proof, Option<usize>)> {
        if self.parents & !3 != 0
            || self.terminal & !7 != 0
            || self.transfers != IDS
            || self.persisted.iter().any(|m| m & !3 != 0)
        {
            return None;
        }
        let mut frontier = 0;
        for (i, t) in self.transfers.iter().enumerate() {
            let parent_bit = if t.parent == L.parent { 1 } else { 2 };
            if self.parents & parent_bit != 0 {
                frontier |= 1 << i;
            }
        }
        if frontier & !self.terminal != 0 {
            return None;
        }
        let segments: [Segment; 2] = std::array::from_fn(|i| {
            let local = 1u8 << i;
            let wide = 1u8 << 2;
            let mut later = [0u8; 3];
            match self.before_x[i] {
                Some(true) => later[i] = wide,
                Some(false) => later[2] = local,
                None => {}
            }
            let persisted = self.persisted[i];
            let durable = (if persisted & 1 != 0 { local } else { 0 })
                | (if persisted & 2 != 0 { wide } else { 0 });
            Segment {
                active: local | wide,
                durable,
                later,
            }
        });
        atomic(&segments, frontier)
    }
}
#[test]
fn split_children_do_not_share_one_position() {
    let left = Segment {
        active: 3,
        durable: 2,
        later: [2, 0, 0],
    };
    let right = Segment {
        active: 3,
        durable: 1,
        later: [0, 1, 0],
    };
    assert_eq!(atomic(&[left, right], 3), None);
    assert_eq!(
        Input::fixture(3, [2, 1], [Some(true), Some(false)]).decide(),
        Some((Proof::Covered, None))
    );
}
#[test]
fn parent_shortcut_hides_a_real_gap() {
    // Left L<X is known, right has no evidence. Persist only X.
    // Merging siblings would incorrectly infer R<X.
    let left = Segment {
        active: 3,
        durable: 2,
        later: [2, 0, 0],
    };
    let right = Segment {
        active: 3,
        durable: 2,
        later: [0; 3],
    };
    assert_eq!(atomic(&[left, right], 3), Some((Proof::Covered, None)));
    assert_eq!(
        Input::fixture(3, [2, 2], [Some(true), None]).decide(),
        Some((
            Proof::Counterexample {
                missing: 1,
                order: [0, 2, 1]
            },
            Some(1)
        ))
    );
}

#[test]
fn admission_is_parent_level_but_terminal_and_identity_are_per_child() {
    let mut q = Input::fixture(1, [3, 3], [None, None]);
    for terminals in 0..8 {
        q.terminal = terminals;
        assert_eq!(q.decide().is_some(), terminals & 3 == 3);
    }
    for bad in [L, X, Ticket { epoch: 1, ..R }, Ticket { parent: 8, ..R }] {
        q.transfers[1] = bad;
        assert_eq!(q.decide(), None);
    }
}
