//! Four abstract units. Active entries become retained records in place.
//! One temporary unit for serialized terminal processing; no such allocation
//! for delivery barriers. No time-based evidence of closure.
use super::*;
use std::collections::BTreeMap;
const LIMIT: usize = 4;
#[derive(Default)]
struct Pool {
    cells: BTreeMap<u64, Sink>,
    peak: usize,
    duplicate: usize,
}
impl Pool {
    fn admit(&mut self, id: u64, reserve: usize) -> bool {
        if self.cells.len() + reserve >= LIMIT || self.cells.contains_key(&id) {
            return false;
        }
        self.cells.insert(id, Sink::default());
        self.peak = self.peak.max(self.cells.len());
        true
    }
    fn terminal(&mut self, msg: Completion) -> bool {
        if self.cells.len() >= LIMIT {
            return false;
        }
        self.peak = self.peak.max(self.cells.len() + 1);
        let cell = self.cells.get_mut(&msg.parent).unwrap();
        assert!(cell.0.is_empty());
        cell.apply_once(msg);
        true
    }
    fn late(&mut self, msg: Completion) {
        let cell = self.cells.entry(msg.parent).or_default();
        let before = cell.0.len();
        cell.apply_once(msg);
        self.duplicate += cell.0.len() - before;
        self.peak = self.peak.max(self.cells.len());
    }
}
#[test]
fn retained_pressure_and_terminal_headroom() {
    let prior = include_str!("../../fixtures/join185.csv");
    for result in [Outcome167::Data(66), Outcome167::Failed] {
        let msg = |parent| Completion {
            parent,
            generation: 8,
            result,
        };
        assert!(
            prior
                .lines()
                .any(|l| l.starts_with(&format!("{result:?},EEE,closed,1,0,true,true,")))
        );
        for mode in ["evict", "unreserved", "reserve"] {
            for barrier in [false, true] {
                for late_first in [false, true] {
                    let mut pool = Pool::default();
                    let spare = usize::from(mode != "unreserved");
                    assert!(pool.admit(91, spare) && pool.terminal(msg(91)));
                    for id in [92, 93] {
                        assert!(pool.admit(id, spare));
                    }
                    // Fault: discard the old record under pressure, without proof.
                    if mode == "evict" {
                        pool.cells.remove(&91);
                    }
                    let admitted = pool.admit(94, spare);
                    assert_eq!(admitted, mode != "reserve");
                    if late_first {
                        pool.late(msg(91));
                    }
                    let mut waiting = vec![92, 93];
                    waiting.retain(|&id| !pool.terminal(msg(id)));
                    let early = 2 - waiting.len();
                    if !late_first {
                        pool.late(msg(91));
                    }
                    assert_eq!(pool.duplicate, usize::from(mode == "evict"));
                    assert_eq!(
                        early,
                        if mode == "reserve" || (mode == "evict" && !late_first) {
                            2
                        } else {
                            0
                        }
                    );
                    for _ in 0..3 {
                        assert!(!pool.admit(95, spare));
                    }
                    assert!(pool.cells.contains_key(&91));
                    if barrier {
                        pool.cells.remove(&91);
                    }
                    waiting.retain(|&id| !pool.terminal(msg(id)));
                    let done = 2 - waiting.len();
                    let later = pool.admit(95, spare);
                    assert_eq!(later, barrier && mode != "evict");
                    assert_eq!(done, if barrier { 2 } else { early });
                    assert_eq!(pool.cells.contains_key(&91), !barrier);
                    assert!(pool.peak <= LIMIT);
                    for id in [92, 93] {
                        assert_eq!(pool.cells[&id].0.len(), usize::from(!waiting.contains(&id)));
                    }
                    println!(
                        "JON186,{result:?},{mode},{barrier},{late_first},{admitted},{early},{done},{later},{},{}",
                        pool.duplicate, pool.peak
                    );
                }
            }
        }
    }
}

#[path = "join187.rs"]
mod join187;
