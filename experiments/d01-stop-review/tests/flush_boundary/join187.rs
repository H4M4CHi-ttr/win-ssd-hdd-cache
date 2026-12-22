//! One reserved temporary unit, queue links assumed included in the cells.
//! IDs 92 and 93 both observe a free slot before either acquires it.
//! A stream requires confirmed retirement of each predecessor, never eviction.
use super::*;
use std::collections::VecDeque;

#[test]
fn compete_for_terminal_headroom() {
    for result in [Outcome167::Data(66), Outcome167::Failed] {
        let msg = |parent| Completion {
            parent,
            generation: 8,
            result,
        };
        for [first, second] in [[92, 93], [93, 92]] {
            for mode in [
                "fifo",
                "stale",
                "stalled",
                "lost_wake",
                "fifo_stream",
                "barging_stream",
            ] {
                let mut pool = Pool::default();
                for id in [91, first, second] {
                    assert!(pool.admit(id, 1));
                }
                assert!(pool.terminal(msg(91)));
                let mut owners = Vec::new();
                let mut waiting = VecDeque::new();
                let snapshots = [owners.is_empty(); 2];
                for (i, id) in [first, second].into_iter().enumerate() {
                    if owners.is_empty() || (mode == "stale" && snapshots[i]) {
                        owners.push(id);
                    } else {
                        waiting.push_back(id);
                    }
                }
                let mut peak = pool.cells.len() + owners.len();
                let mut done = Vec::new();
                let mut path = String::new();
                let mut blocked = 0;
                for tick in 0..6 {
                    assert!(!pool.admit(200 + tick, 1));
                    blocked += 1;
                    path.push_str(&format!("{owners:?}/{waiting:?};").replace(",", "+"));
                    if peak > LIMIT {
                        break;
                    } // stop the fault at the first overcommit
                    if mode == "stalled" || owners.is_empty() {
                        continue;
                    }
                    let old = owners.pop().unwrap();
                    assert!(!done.contains(&old));
                    assert!(pool.terminal(msg(old)));
                    done.push(old);
                    if mode != "lost_wake"
                        && mode != "barging_stream"
                        && let Some(next) = waiting.pop_front()
                    {
                        owners.push(next);
                    }
                    if mode.ends_with("_stream") {
                        // External barrier for old only; 91 remains pinned.
                        assert_eq!(pool.cells[&old].0.len(), 1);
                        pool.cells.remove(&old);
                        let newcomer = 100 + tick;
                        assert!(pool.admit(newcomer, 1));
                        if owners.is_empty() {
                            owners.push(newcomer);
                        } else {
                            waiting.push_back(newcomer);
                        }
                    }
                    peak = peak.max(pool.cells.len() + owners.len());
                    assert_eq!(pool.cells[&91].0.len(), 1);
                }
                match mode {
                    "fifo" => {
                        assert_eq!(done, [first, second]);
                        assert!(owners.is_empty() && waiting.is_empty());
                    }
                    "fifo_stream" => {
                        assert_eq!(done[..2], [first, second]);
                        assert_eq!(done.len(), 6);
                    }
                    "stale" => assert_eq!(peak, 5),
                    "stalled" => {
                        assert_eq!(owners, [first]);
                        assert!(done.is_empty());
                    }
                    "lost_wake" => {
                        assert!(owners.is_empty());
                        assert_eq!(done, [first]);
                    }
                    "barging_stream" => {
                        assert_eq!(done.len(), 6);
                        assert!(!done.contains(&second));
                    }
                    _ => unreachable!(),
                }
                assert_eq!(peak > LIMIT, mode == "stale");
                if matches!(mode, "stalled" | "lost_wake" | "barging_stream") {
                    assert_eq!(waiting.front(), Some(&second));
                    assert!(pool.cells[&second].0.is_empty());
                }
                println!(
                    "JON187,{result:?},{mode},{first},{second},{peak},{blocked},{},{},{path}",
                    done.len(),
                    done.contains(&second)
                );
            }
        }
    }
}

#[path = "join188.rs"]
mod join188;
