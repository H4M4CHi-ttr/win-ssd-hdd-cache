//! Synthetic admission serial, sampled at successful full synchronization.
//! Existing exclusion at the final commit is assumed, not retested.
use super::*;

struct Receipt {
    at_sync: u64,
    evidence: Renewal,
}
impl Receipt {
    fn valid_at_commit(&self, admitted: u64) -> bool {
        self.at_sync == admitted && self.evidence.permits()
    }
}

#[test]
fn full_sync_receipt_expires_on_write_admission() {
    for first in 0..2 {
        for phase in [
            "none",
            "after_sync",
            "between_reads",
            "after_reads",
            "after_vote",
        ] {
            let mut admitted = 7u64;
            let mut receipt = Receipt {
                at_sync: admitted,
                evidence: Renewal {
                    invalidated: 3,
                    sync_receipt: Some((EXPECTED, 0, 2)),
                    rechecked: vec![],
                },
            };
            let mut preliminary = false;
            for (step, boundary) in ["after_sync", "between_reads", "after_reads", "after_vote"]
                .into_iter()
                .enumerate()
            {
                if phase == boundary {
                    // Accepted only. Neither origin generation nor bytes have changed yet.
                    admitted = admitted.checked_add(1).unwrap();
                }
                match step {
                    0 => receipt.evidence.rechecked.push((EXPECTED, first, 1)),
                    1 => receipt.evidence.rechecked.push((EXPECTED, 1 - first, 1)),
                    2 => preliminary = receipt.valid_at_commit(admitted),
                    _ => {}
                }
            }
            let unbound = receipt.evidence.permits();
            let final_ok = receipt.valid_at_commit(admitted);
            assert!(unbound);
            assert_eq!(preliminary, matches!(phase, "none" | "after_vote"));
            assert_eq!(final_ok, phase == "none");
            // Re-reading the whole origin cannot refresh the original receipt.
            receipt.evidence.rechecked = vec![(EXPECTED, 0, 2)];
            assert_eq!(receipt.valid_at_commit(admitted), final_ok);
            println!("JON161,{first},{phase},{unbound},{preliminary},{final_ok}");
        }
    }
}

#[path = "join162.rs"]
mod join162;
