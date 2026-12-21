//! Compare a stale full replacement with two serialized commit rules.
//! The revision and complete state change together in this host model.
use super::*;

fn snapshot116(s: &Shared) -> Shared {
    let i = &s.intake;
    Shared {
        intake: Intake {
            closed: i.closed,
            requested: i.requested,
            pending: i.pending.clone(),
            members: i.members.clone(),
            frozen: i.frozen.clone(),
        },
        work: s.work.clone(),
    }
}
#[derive(Clone, Copy)]
enum Update {
    Publish(Assignment),
    Handoff(Assignment),
}
impl Update {
    fn apply(self, s: &mut Shared) -> bool {
        match self {
            Self::Publish(a) => s.finish(a),
            Self::Handoff(a) => s.replace(a).is_some(),
        }
    }
}
struct Store {
    revision: u64,
    state: Shared,
}
impl Store {
    fn prepare(&self, op: Update) -> (u64, Shared) {
        let mut image = snapshot116(&self.state);
        assert!(op.apply(&mut image));
        (self.revision, image)
    }
    fn install(&mut self, (observed, image): (u64, Shared)) -> bool {
        install_at_revision(&mut self.revision, &mut self.state, observed, image)
    }
}
// The stop-list and identity fixtures use the same serialized commit boundary.
fn install_at_revision<T>(revision: &mut u64, state: &mut T, observed: u64, image: T) -> bool {
    if *revision != observed {
        return false;
    }
    let Some(next) = observed.checked_add(1) else {
        return false;
    };
    *state = image;
    *revision = next;
    true
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Strategy {
    Blind,
    Revision,
    ByTicket,
}

#[test]
fn different_reservations_cannot_undo_each_other() {
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut log = trial.log;
    for id in ids {
        log.push(read(id.request, 0, 2));
    }
    for id in ids {
        fallback(&mut log, id.request, id.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &log));
    assert_eq!(done.evidence().terminal, Terminal::Drained);
    let mut orders = vec![];
    permutations(&mut vec![], &mut orders);
    let mut totals = [[0usize; 6]; 3];
    for order in orders {
        let pos = |v| order.iter().position(|&x| x == v).unwrap();
        if pos(0) > pos(1) || pos(2) > pos(3) {
            continue;
        }
        let seq: String = order.iter().map(|&i| ['P', 'p', 'H', 'h'][i]).collect();
        let overlap = pos(0).max(pos(2)) < pos(1).min(pos(3));
        for side in 0..2 {
            let publish = Assignment {
                id: ids[side],
                epoch: 7,
            };
            let old = Assignment {
                id: ids[1 - side],
                epoch: 7,
            };
            let new = Assignment { epoch: 8, ..old };
            let ops = [Update::Publish(publish), Update::Handoff(old)];
            for reverse in [false, true] {
                for (idx, mode) in [Strategy::Blind, Strategy::Revision, Strategy::ByTicket]
                    .into_iter()
                    .enumerate()
                {
                    let mut store = Store {
                        revision: 1,
                        state: Shared {
                            intake: setup(publish, old.id).intake,
                            work: vec![],
                        },
                    };
                    for a in if reverse {
                        [old, publish]
                    } else {
                        [publish, old]
                    } {
                        assert!(store.state.begin(a));
                    }
                    let mut pending = [None, None];
                    let mut conflicts = 0;
                    for (step, &e) in order.iter().enumerate() {
                        let j = e / 2;
                        if e % 2 == 0 {
                            pending[j] = Some(store.prepare(ops[j]));
                        } else {
                            let image = pending[j].take().unwrap();
                            match mode {
                                Strategy::Blind => {
                                    store.state = image.1;
                                    store.revision += 1;
                                }
                                Strategy::Revision => {
                                    if !store.install(image) {
                                        conflicts += 1;
                                        assert_eq!(store.revision, 2);
                                        store.state.poll();
                                        assert!(store.state.intake.frozen.is_none());
                                        let fresh = store.prepare(ops[j]);
                                        assert!(store.install(fresh));
                                    }
                                }
                                Strategy::ByTicket => {
                                    // Discard the saved image, use the live owner and ID.
                                    assert!(ops[j].apply(&mut store.state));
                                    store.revision += 1;
                                }
                            }
                        }
                        store.state.poll();
                        assert!(store.state.intake.frozen.is_none());
                        if mode != Strategy::Blind {
                            store.state.verify(
                                [publish, if step >= pos(3) { new } else { old }],
                                [step >= pos(1), false],
                            );
                        }
                    }
                    assert_eq!(store.revision, 3);
                    let s = &mut store.state;
                    let lost_publish = !s.intake.members.contains(&publish.id);
                    let lost_handoff = !s.work.contains(&new);
                    assert_eq!(
                        lost_publish,
                        mode == Strategy::Blind && overlap && pos(1) < pos(3)
                    );
                    assert_eq!(
                        lost_handoff,
                        mode == Strategy::Blind && overlap && pos(3) < pos(1)
                    );
                    assert_eq!(
                        conflicts,
                        usize::from(mode == Strategy::Revision && overlap)
                    );
                    // Probe stale authority on a clone only.
                    assert_eq!(snapshot116(s).finish(old), lost_handoff);
                    assert_eq!(snapshot116(s).finish(publish), lost_publish);
                    let mut changes = 0;
                    if mode != Strategy::Blind {
                        assert!(!s.finish(old));
                        assert!(!s.finish(publish));
                        assert!(s.finish(new));
                        assert!(!s.finish(new));
                        s.poll();
                        s.verify([publish, new], [true, true]);
                        let mut gate = ready_barrier();
                        let mut replay = log.clone();
                        let mut pair = ids.map(|owner| Fence {
                            expected: Receipt107 {
                                owner,
                                result: done.caller_result(owner.request).unwrap().clone(),
                            },
                            returned: false,
                            retired: false,
                            stop: None,
                        });
                        for i in 0..2 {
                            let ack = pair[i].expected.clone();
                            assert!(pair[i].receive(&ack));
                            replay.push(control("retire_request", ids[i].request));
                            let r = run_trace(&crate::trace("4141", &replay));
                            assert!(pair[i].retire(ids[i], &replay, &r, replay.len() - 1));
                            let released = gate.release(LIVE, ready(&pair, &r));
                            assert_eq!(released, i == 1);
                            if released {
                                mutate(&mut replay);
                                changes += 1;
                            }
                        }
                        assert!(!gate.release(LIVE, true));
                        assert_eq!(changes, 1);
                    }
                    for (a, v) in totals[idx].iter_mut().zip([
                        1,
                        overlap as usize,
                        lost_publish as usize,
                        lost_handoff as usize,
                        conflicts,
                        changes,
                    ]) {
                        *a += v;
                    }
                    println!(
                        "WRI116,{mode:?},{},{reverse},{seq},{overlap},{lost_publish},{lost_handoff},{conflicts},{changes}",
                        publish.id.request
                    );
                }
            }
        }
    }
    assert_eq!(
        totals,
        [
            [24, 16, 8, 8, 0, 0],
            [24, 16, 0, 0, 16, 24],
            [24, 16, 0, 0, 0, 24]
        ]
    );
    println!("SUM116 {totals:?}");
}

#[path = "snapshot117.rs"]
mod snapshot117;
