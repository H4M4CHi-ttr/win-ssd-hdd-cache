//! S start, B hidden backend durability boundary, A accept,
//! C complete WRITE, N successful sync notification. No independent
//! inclusion record for the concurrent WRITE is given to the gate.
use super::*;

fn receipt(serial: u64) -> Receipt {
    Receipt {
        at_sync: serial,
        evidence: Renewal {
            invalidated: 3,
            sync_receipt: Some((EXPECTED, 0, 2)),
            rechecked: vec![(EXPECTED, 0, 2)],
        },
    }
}

#[test]
fn sync_success_does_not_extend_start_frontier() {
    let mut paired = Vec::new();
    for order in ["SBN", "ACSBN", "SABN", "SBAN", "SABCN", "SBACN", "SACBN"] {
        let mut admitted = 7u64;
        let mut completed = 7u64;
        let mut start = None;
        let mut durable = None;
        let mut notified = None;
        for event in order.chars() {
            match event {
                'S' => {
                    assert_eq!(admitted, completed);
                    start = Some(admitted);
                }
                'A' => admitted += 1,
                'C' => completed = admitted,
                'B' => durable = Some(completed), // test oracle only
                'N' => notified = Some(admitted),
                _ => unreachable!(),
            }
        }
        let start = start.unwrap();
        let notified = notified.unwrap();
        let durable = durable.unwrap();
        let drained = admitted == completed;
        let sampled_late = receipt(notified).valid_at_commit(admitted);
        let safe = drained && receipt(start).valid_at_commit(admitted);
        assert_eq!(safe, matches!(order, "SBN" | "ACSBN"));
        assert!(sampled_late);
        assert!(!safe || durable >= admitted);
        if order == "SBACN" || order == "SACBN" {
            paired.push((
                (order.replace('B', ""), start, notified, completed, safe),
                durable,
            ));
        }
        println!(
            "JON162,{order},{start},{notified},{completed},{durable},{sampled_late},{},{safe}",
            sampled_late && drained
        );
    }
    assert_eq!(paired.len(), 2);
    assert_eq!(paired[0].0, paired[1].0);
    assert_ne!(paired[0].1, paired[1].1);
}

#[path = "join163.rs"]
mod join163;

#[path = "join164.rs"]
mod join164;
