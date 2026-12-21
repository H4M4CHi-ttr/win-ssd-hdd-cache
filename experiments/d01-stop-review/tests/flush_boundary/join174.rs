//! Only synthetic snapshots. A source-side closed manifest is an assumption.
//! The oracle's full history is never passed to the recovery function.
use super::*;
type Row174 = (u64, u64, u64, Key, u64); // sequence, terminal, issue, key, charge
struct Manifest {
    epoch: u64,
    closed: bool,
    rows: Vec<Row174>,
}
fn checked(rows: &[Row174], m: Option<&Manifest>) -> Journal {
    let contiguous = rows.iter().enumerate().all(|(i, r)| r.0 == i as u64 + 1);
    let complete = contiguous && m.is_some_and(|x| x.epoch == 8 && x.closed && x.rows == rows);
    Journal {
        complete,
        rows: rows
            .iter()
            .map(|&(_, serial, issue, key, bytes)| Link {
                serial,
                issue,
                key,
                bytes,
            })
            .collect(),
    }
}

#[test]
fn apparent_uniqueness_after_loss() {
    for size in [3, 4] {
        let a = (1, 71, 101, (41, 8), size);
        let b = (2, 72, 102, (10, 8), 3);
        let c = (3, 71, 103, (11, 8), 5);
        let visible = [a, b];
        for (world, truth) in [
            ("unique", vec![a, b]),
            ("tail", vec![a, b, c]),
            ("substitution", vec![a, (2, c.1, c.2, c.3, c.4)]),
        ] {
            let unique = truth.iter().filter(|r| r.1 == 71).count() == 1;
            assert_eq!(visible.iter().filter(|r| r.1 == 71).count(), 1);
            for mode in ["none", "open", "old", "independent", "shared_loss"] {
                // shared_loss is a fault control: both sources silently omit the same facts.
                let witness = (mode != "none").then(|| Manifest {
                    epoch: if mode == "old" { 7 } else { 8 },
                    closed: mode != "open",
                    rows: if mode == "shared_loss" {
                        visible.to_vec()
                    } else {
                        truth.clone()
                    },
                });
                let journal = checked(&visible, witness.as_ref());
                let t = Ticket170 {
                    id: 41,
                    generation: 8,
                    bytes: size,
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
                assert!(owner.slots.reserve(41, size));
                let released = recover(&mut owner, 101, 71, &journal);
                assert_eq!(
                    released,
                    mode == "shared_loss" || (mode == "independent" && unique)
                );
                assert!(!recover(&mut owner, 101, 71, &journal));
                assert_eq!(
                    owner.slots.usage(),
                    if released { (2, 8) } else { (3, 8 + size) }
                );
                for id in [10, 11] {
                    assert!(owner.slots.pool.0[&id].1.retained.is_some());
                }
                let count_ok = truth.len() == visible.len()
                    && truth.last().unwrap().0 == visible.last().unwrap().0;
                assert_eq!(count_ok, world != "tail");
                println!(
                    "JON174,{size},{world},{mode},{count_ok},{released},{}",
                    released && !unique
                );
            }
        }
    }
}
