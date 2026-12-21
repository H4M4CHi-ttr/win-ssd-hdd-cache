//! One reservation, two potential registrars. No real threads or OS locks.
//! F compares, O consumes and inserts, H requests handoff, N is the
//! successor's slot, B independently registers the other reservation.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Split,
    Guarded,
    Conditional,
}

#[test]
fn handoff_linearizes_against_final_consumption() {
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let mut permutations4 = vec![];
    permutations(&mut vec![], &mut permutations4);
    let mut totals = [[0usize; 7]; 3];
    for p in permutations4 {
        let base: Vec<_> = p.iter().map(|&j| ['F', 'O', 'H', 'N'][j]).collect();
        let at = |c| base.iter().position(|&x| x == c).unwrap();
        if at('F') > at('O') || at('H') > at('N') {
            continue;
        }
        for insert in 0..5 {
            let mut seq = base.clone();
            seq.insert(insert, 'B');
            let pos = |c| seq.iter().position(|&e| e == c).unwrap();
            let overlap = pos('F') < pos('H') && pos('H') < pos('O');
            for side in 0..2 {
                let old = Assignment {
                    id: ids[side],
                    epoch: 7,
                };
                let new = Assignment { epoch: 8, ..old };
                let other = ids[1 - side];
                for successor in [false, true] {
                    for (idx, model) in [Model::Split, Model::Guarded, Model::Conditional]
                        .into_iter()
                        .enumerate()
                    {
                        let mut reg = setup(old, other);
                        assert!(check(&reg, old).is_some()); // preliminary check always passed
                        let (mut compared, mut held, mut queued, mut queued_new) =
                            (None, false, false, false);
                        let (mut transferred, mut old_ok, mut new_ok, mut stale) =
                            (false, false, false, false);
                        let mut delayed = false;
                        let mut bad_freeze = false;
                        // Reference order chosen by the model's linearization point.
                        let old_first =
                            pos(if model == Model::Guarded { 'F' } else { 'O' }) < pos('H');
                        for (step, event) in seq.iter().enumerate() {
                            match event {
                                'F' => {
                                    compared = check(&reg, old);
                                    held = model == Model::Guarded && compared.is_some();
                                }
                                'H' => {
                                    if held {
                                        queued = true;
                                        delayed = true;
                                    } else {
                                        transferred = reg.handoff(old);
                                    }
                                }
                                'N' if successor => {
                                    if queued {
                                        queued_new = true;
                                    } else {
                                        new_ok = reg.deliver(new);
                                    }
                                }
                                'N' => {}
                                'O' => {
                                    // Only Conditional compares inside the consumption
                                    // operation. Guarded keeps H out across both steps.
                                    old_ok =
                                        finalize(&mut reg, compared, model != Model::Conditional);
                                    stale = old_ok && reg.current != old;
                                    held = false;
                                    if queued {
                                        transferred = reg.handoff(old);
                                        queued = false;
                                        if queued_new {
                                            new_ok = reg.deliver(new);
                                            queued_new = false;
                                        }
                                    }
                                }
                                'B' => assert!(reg.intake.register(other)),
                                _ => unreachable!(),
                            }
                            reg.intake.poll();
                            let target_done = if old_first {
                                step >= pos('O')
                            } else {
                                successor && step >= pos('N')
                            };
                            let should_freeze = target_done && step >= pos('B');
                            bad_freeze |= reg.intake.frozen.is_some() && !should_freeze;
                            if model != Model::Split {
                                assert_eq!(reg.intake.pending.contains(&old.id), !target_done);
                                assert_eq!(reg.intake.frozen.is_some(), should_freeze);
                                assert!(!stale);
                            }
                            assert_eq!(reg.intake.pending.contains(&other), step < pos('B'));
                            assert_eq!(
                                reg.intake
                                    .members
                                    .iter()
                                    .filter(|&&id| id == old.id)
                                    .count(),
                                usize::from(old_ok) + usize::from(new_ok)
                            );
                            assert!(!(old_ok && new_ok));
                        }
                        assert!(!held && !queued && !queued_new);
                        assert_eq!(delayed, model == Model::Guarded && overlap);
                        assert_eq!(transferred, !old_first);
                        assert_eq!(
                            stale,
                            model == Model::Split && overlap && (!successor || pos('O') < pos('N'))
                        );
                        if model != Model::Split {
                            assert_eq!(old_ok, old_first);
                            assert_eq!(new_ok, !old_first && successor);
                            assert!(!bad_freeze);
                        }
                        assert!(!reg.deliver(old));
                        let frozen = reg.intake.frozen.is_some();
                        if frozen {
                            assert_eq!(reg.intake.members.len(), 2);
                        } else {
                            assert!(reg.intake.pending == [old.id]);
                        }
                        for (v, n) in totals[idx]
                            .iter_mut()
                            .zip([true, overlap, stale, bad_freeze, delayed, frozen, !frozen])
                        {
                            *v += usize::from(n);
                        }
                        println!(
                            "LIN113,{model:?},{},{},{successor},{overlap},{delayed},{transferred},{old_ok},{new_ok},{stale},{bad_freeze},{frozen}",
                            old.id.request,
                            seq.iter().collect::<String>()
                        );
                    }
                }
            }
        }
    }
    assert_eq!(totals[0][..4], [120, 40, 30, 28]);
    for a in &totals[1..] {
        assert_eq!(a[..4], [120, 40, 0, 0]);
    }
    println!("SUM113 {totals:?}");
}

#[path = "transfer114.rs"]
mod transfer114;
