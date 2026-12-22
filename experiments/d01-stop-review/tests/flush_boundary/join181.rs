//! New synthetic histories only. Receiver survives worker replacement.
//! One authoritative cell per parent incarnation. In this model the write
//! to that cell IS delivery, not a log preceding a separate external effect.
//! A sender's Unknown alone never authorizes a retry or a charge return.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq)]
struct Completion {
    parent: u64,
    generation: u64,
    result: Outcome167,
}
struct Receiver {
    authorized: Completion,
    accepted: Option<Completion>,
}
impl Receiver {
    fn accept(&mut self, msg: Completion) -> bool {
        if msg != self.authorized || self.accepted.is_some() {
            return false;
        }
        self.accepted = Some(msg);
        true
    }
}
fn reconcile(
    sender: Delivery180,
    receipt: Option<Completion>,
    expected: Completion,
) -> Delivery180 {
    if receipt == Some(expected) {
        Delivery180::Done
    } else {
        sender
    }
}
#[test]
fn receiver_owned_parent_completion() {
    let previous = include_str!("../../fixtures/join180.csv");
    let unresolved: Vec<_> = previous
        .lines()
        .filter(|row| row.contains(",uncertain_"))
        .map(|row| {
            let cols: Vec<_> = row.split(',').collect();
            assert_eq!(cols[5], "0");
            (cols[0], cols[4])
        })
        .collect();
    assert_eq!(unresolved.len(), 2);
    assert_eq!(unresolved[0].0, unresolved[1].0);
    assert_ne!(unresolved[0].1, unresolved[1].1);
    for result in [Outcome167::Data(66), Outcome167::Failed] {
        let expected = Completion {
            parent: 91,
            generation: 8,
            result,
        };
        let stale = Completion {
            generation: 7,
            ..expected
        };
        let other = Completion {
            parent: 92,
            ..expected
        };
        let conflict = Completion {
            result: if result == Outcome167::Failed {
                Outcome167::Data(66)
            } else {
                Outcome167::Failed
            },
            ..expected
        };
        for (mode, arrivals, can_confirm) in [
            ("old_first", "ON", true),
            ("new_first", "NO", true),
            ("duplicate", "OONN", true),
            ("foreign_then_valid", "SGN", true),
            ("conflict_after", "OX", true),
            ("stale_only", "S", false),
            ("wrong_parent", "G", false),
            ("conflict_only", "X", false),
            ("stale_receipt", "O", false),
            ("wrong_result_receipt", "N", false),
            ("sender_only_arrived", "O", false),
            ("sender_only_missing", "", false),
        ] {
            let mut receiver = Receiver {
                authorized: expected,
                accepted: None,
            };
            let mut count = 0;
            // Pre-scheduled callbacks. No sender retry based on uncertainty.
            for e in arrivals.chars() {
                let msg = match e {
                    'O' | 'N' => expected,
                    'S' => stale,
                    'G' => other,
                    'X' => conflict,
                    _ => unreachable!(),
                };
                count += usize::from(receiver.accept(msg));
                assert!(count <= 1);
            }
            assert_eq!(count, usize::from(arrivals.contains(['O', 'N'])));
            assert_eq!(
                receiver.accepted,
                if count == 1 { Some(expected) } else { None }
            );
            let receipt = match mode {
                "sender_only_arrived" | "sender_only_missing" => None,
                "stale_receipt" => Some(stale),
                "wrong_result_receipt" => Some(conflict),
                _ => receiver.accepted,
            };
            let mut state = Delivery180::Unknown;
            let t = Ticket170 {
                id: 1,
                generation: 8,
                bytes: 4,
                right: AtomicU8::new(TERMINATED171),
            };
            let mut owner = Owner170 {
                slots: Slots {
                    pool: Pool168::default(),
                    pending: None,
                },
                live: &t,
            };
            assert!(owner.slots.pool.admit(10, 3) && owner.slots.pool.admit(11, 5));
            owner.slots.pool.expire();
            assert!(owner.slots.reserve(1, 4));
            // As in the two 180 histories, the child was already processed.
            let mut refunds = 0;
            for _ in 0..2 {
                state = reconcile(state, receipt, expected);
                if state == Delivery180::Done {
                    refunds += usize::from(settle(&mut owner, (1, 8)));
                }
            }
            assert_eq!(refunds, usize::from(can_confirm));
            assert_eq!(
                owner.slots.usage(),
                if can_confirm { (2, 8) } else { (3, 12) }
            );
            println!("JON181,{result:?},{mode},{count},{refunds}");
        }
    }
}

#[path = "join182.rs"]
mod join182;
