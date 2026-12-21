//! Separate atomic list replacements and reads. The target revision is
//! supplied independently; equality between local versions is insufficient.
use super::*;
type Snapshot<'a> = (u64, &'a [Item], &'a Inventory);

fn decide135(view: Snapshot<'_>, latest: Option<u64>, s: Submission, b: Birth) -> Finding {
    let (version, rows, expected) = view;
    if latest != Some(version) || expected.revision != version {
        return Finding::Unknown;
    }
    classify(version, rows, Some(expected), s, b)
}
fn orders135(path: &mut Vec<char>, out: &mut Vec<Vec<char>>) {
    if path.len() == 4 {
        out.push(path.clone());
        return;
    }
    for e in ['L', 'I', 'l', 'i'] {
        if !path.contains(&e) {
            path.push(e);
            orders135(path, out);
            path.pop();
        }
    }
}

pub(super) fn audit(
    a: Item,
    b: Item,
    retry: Submission,
    new: Submission,
    old_birth: Birth,
    proof: Birth,
    expected: &Inventory,
    order: usize,
    prior: &str,
    stage: &str,
) {
    use Finding::*;
    commit136::check(a, b, retry, new, proof, expected, order, prior, stage);
    let mut paths = vec![];
    orders135(&mut vec![], &mut paths);
    assert_eq!(paths.len(), 24);
    let mut all = [[0usize; 5]; 2];
    for (shape, same) in [false, true].into_iter().enumerate() {
        let previous = if same {
            a.key
        } else {
            Ticket {
                request: 44,
                ..a.key
            }
        };
        let prev_rows = [
            Item {
                number: 0,
                revision: 1,
                key: previous,
                image: initial(previous),
            },
            Item { revision: 1, ..b },
        ];
        let prev_inventory = Inventory {
            revision: 1,
            expected: vec![previous, b.key],
        };
        let rows = [a, b];
        assert!(complete(1, &prev_rows, Some(&prev_inventory)));
        assert!(complete(2, &rows, Some(expected)));
        let mut unique = BTreeSet::new();
        for path in &paths {
            assert!(unique.insert(path.clone()));
            let mut current = (1u64, &prev_rows[..], &prev_inventory);
            let (mut captured, mut inventory) = (None, None);
            let mut first = None;
            for e in path {
                match e {
                    'L' => {
                        current.0 = 2;
                        current.1 = &rows;
                    }
                    'I' => current.2 = expected,
                    'l' => captured = Some((current.0, current.1)),
                    'i' => inventory = Some(current.2),
                    _ => unreachable!(),
                }
                if current.0 != current.2.revision {
                    assert_eq!(decide135(current, Some(2), new, proof), Unknown);
                    assert_ne!(decide135(current, Some(2), retry, old_birth), NewIdentity);
                }
                if let (Some((v, list)), Some(inv)) = (captured, inventory) {
                    let snapshot = (v, list, inv);
                    let observations = (
                        decide135(snapshot, Some(2), retry, old_birth),
                        decide135(snapshot, Some(2), new, proof),
                    );
                    if let Some(saved) = first {
                        assert_eq!(observations, saved);
                    }
                    first = Some(observations);
                    assert_eq!(decide135(snapshot, None, new, proof), Unknown);
                }
            }
            let pos = |x| path.iter().position(|&y| x == y).unwrap();
            let list_new = pos('L') < pos('l');
            let inv_new = pos('I') < pos('i');
            let bucket = 2 * usize::from(list_new) + usize::from(inv_new);
            let (old_result, new_result) = first.unwrap();
            assert_eq!(old_result, if bucket == 3 { KnownHold } else { Unknown });
            assert_eq!(new_result, if bucket == 3 { NewIdentity } else { Unknown });
            all[shape][bucket] += 1;
            if bucket != 3 {
                // Fresh pair of reads after convergence. Do not patch the old snapshot.
                assert_eq!(decide135(current, Some(2), retry, old_birth), KnownHold);
                assert_eq!(decide135(current, Some(2), new, proof), NewIdentity);
                all[shape][4] += 1;
            }
            assert_ne!(decide135(current, Some(3), new, proof), NewIdentity);
        }
        assert_eq!(all[shape], [6, 6, 6, 6, 18]);
        let [oo, on, no, nn, reread] = all[shape];
        println!("MIX135,{order},{prior},{stage},{same},{oo},{on},{no},{nn},{reread}");
    }
}
#[test]
fn matching_stale_generations_are_not_current() {
    let old = LIVE;
    let other = Ticket { request: 43, ..old };
    let rows = [Item {
        number: 0,
        revision: 1,
        key: other,
        image: initial(other),
    }];
    let inv = Inventory {
        revision: 1,
        expected: vec![other],
    };
    let old_birth = Birth {
        original: old,
        issuer_serial: 1,
    };
    let s = Submission {
        actor: Authority {
            grant: Grant {
                request: old,
                worker: 1,
                slot: MAX,
            },
            generation: 8,
        },
        original: Some(old),
    };
    // Fault: treating the matching local pair as a trusted current generation.
    assert_eq!(
        classify(1, &rows, Some(&inv), s, old_birth),
        Finding::NewIdentity
    );
    assert_eq!(
        decide135((1, &rows, &inv), Some(2), s, old_birth),
        Finding::Unknown
    );
    assert_eq!(
        decide135((1, &rows, &inv), None, s, old_birth),
        Finding::Unknown
    );
    // Shared rollback remains unresolved.
    assert_eq!(
        decide135((1, &rows, &inv), Some(1), s, old_birth),
        Finding::NewIdentity
    );
}

#[path = "commit136.rs"]
mod commit136;
