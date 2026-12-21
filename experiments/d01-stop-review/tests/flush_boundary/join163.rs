//! Continue only two distinct visible states from 162. No backend oracle input.
//! C late WRITE terminal, S fresh sync, O old success, N new success,
//! F new failure, V whole origin recheck, A another admission.
use super::*;

#[test]
fn fresh_barrier_after_mid_sync_admission() {
    let prior = include_str!("../../fixtures/join162.csv");
    let mut prefixes = std::collections::BTreeSet::new();
    for row in prior.lines().skip(1) {
        let fields: Vec<_> = row.split(',').collect();
        if fields[7] == "false" {
            prefixes.insert((
                fields[1].parse::<u64>().unwrap(),
                fields[2].parse::<u64>().unwrap(),
                fields[3].parse::<u64>().unwrap(),
            ));
        }
    }
    assert_eq!(prefixes.len(), 2);
    for (old, initial, done) in prefixes {
        let pending = done != initial;
        let cases: &[(&str, usize)] = if pending {
            &[("SCNV", 0), ("CSOVNV", 1)]
        } else {
            &[
                ("SOOV", 0),
                ("SFOV", 0),
                ("SNONVV", 1),
                ("SVN", 0),
                ("SANV", 0),
            ]
        };
        for &(events, expected) in cases {
            let mut admitted = initial;
            let mut terminal = done;
            let mut issued = None;
            let mut finished = false;
            let mut proof = None;
            let mut resumes = 0;
            let mut writes = vec![initial]; // inherited single WRITE, no retry event
            let old_id = 41u64;
            let new_id = 42u64;
            let mut starts = 0;
            for e in events.chars() {
                match e {
                    'C' => {
                        assert!(terminal < initial);
                        terminal = initial;
                    }
                    'A' => {
                        admitted += 1;
                        writes.push(admitted);
                    }
                    'S' if terminal == admitted && issued.is_none() => {
                        issued = Some((new_id, admitted));
                        starts += 1;
                    }
                    'S' => {}
                    'O' | 'N' | 'F' => {
                        let id = if e == 'O' { old_id } else { new_id };
                        if let Some((bound, serial)) = issued {
                            if !finished && id == bound {
                                finished = true;
                                if e != 'F' {
                                    let mut fresh = receipt(serial);
                                    fresh.evidence.rechecked.clear();
                                    proof = Some(fresh);
                                }
                            }
                        }
                    }
                    'V' => {
                        if let Some(fresh) = proof.as_mut() {
                            fresh.evidence.rechecked = vec![(EXPECTED, 0, 2)];
                            if terminal == admitted && fresh.valid_at_commit(admitted) {
                                resumes += 1;
                                proof = None;
                            }
                        }
                    }
                    _ => unreachable!(),
                }
                assert!(!receipt(old).valid_at_commit(admitted));
                assert!(resumes <= 1);
                if e == 'O' {
                    assert_eq!(resumes, 0);
                }
            }
            assert_eq!(writes.iter().filter(|&&w| w == initial).count(), 1);
            assert_eq!(starts, usize::from(events != "SCNV"));
            assert_eq!(resumes, expected);
            println!("JON163,{done},{events},{starts},{resumes},{}", writes.len());
        }
    }
}
