//! Same four steps and bit convention as 191. A shared, serialized
//! replacement check binds both recovery paths to a new worker generation.
//! Fencing stops future execution, not previously dispatched effects.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq)]
struct Permit {
    path: usize,
    epoch: u64,
}
struct Authority {
    owner: Permit,
    epoch: u64,
    absent_at: Option<(Completion, u64)>,
    outstanding: Option<bool>,
}
impl Authority {
    fn transfer(&mut self, seen: Permit, path: usize, msg: Completion) -> bool {
        if self.owner != seen
            || seen.epoch >= self.epoch
            || self.absent_at != Some((msg, self.epoch))
            || self.outstanding != Some(false)
        {
            return false;
        }
        self.owner = Permit {
            path,
            epoch: self.epoch,
        };
        true
    }
    fn valid(&self, p: Permit) -> bool {
        self.owner == p && p.epoch == self.epoch
    }
}
#[test]
fn competing_restarts_after_claim() {
    for mode in [
        "fenced_absent",
        "not_fenced",
        "stale_absence",
        "unknown_empty",
        "unknown_applied",
        "pending",
        "late_effect",
    ] {
        for old_path in 0..2 {
            for result in [Outcome167::Data(66), Outcome167::Failed] {
                for mask in 0u16..256 {
                    if mask.count_ones() != 4 {
                        continue;
                    }
                    let msg = Completion {
                        parent: 92,
                        generation: 8,
                        result,
                    };
                    let old = Permit {
                        path: old_path,
                        epoch: 1,
                    };
                    let mut gate = Authority {
                        owner: old,
                        epoch: if mode == "not_fenced" { 1 } else { 2 },
                        absent_at: match mode {
                            "not_fenced" | "stale_absence" => Some((msg, 1)),
                            "unknown_empty" | "unknown_applied" => None,
                            _ => Some((msg, 2)),
                        },
                        outstanding: match mode {
                            "pending" | "late_effect" => Some(true),
                            "unknown_empty" | "unknown_applied" => None,
                            _ => Some(false),
                        },
                    };
                    let mut q = Queue {
                        pool: Pool::default(),
                        owner: Some((92, 3)),
                        wait: VecDeque::new(),
                        order: vec![],
                    };
                    assert!(q.pool.admit(92, 2));
                    if mode == "unknown_applied" {
                        assert!(q.pool.terminal(msg));
                    }
                    let mut charge = Charge {
                        outstanding: Some(msg),
                        returns: 0,
                    };
                    let mut step = [0; 2];
                    let mut snapshots = [old; 2];
                    let mut claims = [None; 2];
                    let mut attempts = 0;
                    let mut advances = 0;
                    let mut receipt = None;
                    for tick in 0..8 {
                        let i = ((mask >> tick) & 1) as usize;
                        match step[i] {
                            0 => snapshots[i] = gate.owner,
                            1 => {
                                if gate.transfer(snapshots[i], i, msg) {
                                    claims[i] = Some(gate.owner);
                                }
                            }
                            2 => {
                                if claims[i].is_some_and(|p| gate.valid(p)) {
                                    attempts += 1;
                                    assert!(q.pool.terminal(msg));
                                    receipt = Some(msg);
                                }
                            }
                            3 => {
                                advances +=
                                    usize::from(revisit(&mut q, (92, 3), msg, receipt, &mut charge))
                            }
                            _ => unreachable!(),
                        }
                        step[i] += 1;
                        assert_eq!(gate.valid(old), mode == "not_fenced");
                        assert!(attempts <= 1 && charge.returns <= 1 && advances <= 1);
                    }
                    // A late old effect has no verified terminal or receipt.
                    if mode == "late_effect" {
                        assert!(q.pool.terminal(msg));
                    }
                    let eligible = mode == "fenced_absent";
                    let n = usize::from(eligible);
                    assert_eq!(claims.iter().flatten().count(), n);
                    assert_eq!((attempts, advances, charge.returns), (n, n, n));
                    assert_eq!(charge.outstanding.is_some(), !eligible);
                    assert_eq!(q.owner.is_none(), eligible);
                    let effects = q.pool.cells[&92].0.len();
                    assert_eq!(
                        effects,
                        usize::from(eligible || matches!(mode, "late_effect" | "unknown_applied"))
                    );
                    let winner = claims
                        .iter()
                        .position(Option::is_some)
                        .map_or("held", |i| ["fifo", "independent"][i]);
                    println!(
                        "JON192,{mode},{old_path},{result:?},{mask:08b},{winner},{attempts},{effects},{advances},{}",
                        charge.returns
                    );
                }
            }
        }
    }
}

#[path = "join193.rs"]
mod join193;
