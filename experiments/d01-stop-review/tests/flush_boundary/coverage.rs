//! One byte, one effect per writer. Compare sets of uncovered-target masks,
//! never the identities of the last writers. Inputs use the same parent
//! admission frontier, transfer inventory and durable witnesses throughout.
use super::*;
use universal::switch::Decision;

#[derive(Clone, Copy)]
struct Scope {
    front: u8,
    persisted: u8,
    terminal: u8,
}

fn missing<const N: usize>(s: Scope, order: [usize; N]) -> Option<u8> {
    if !(3..=4).contains(&N) {
        return None;
    }
    let all = (1u8 << N) - 1;
    if (s.front | s.persisted | s.terminal) & !all != 0 || s.front & !s.terminal != 0 {
        return None;
    }
    let mut seen = 0;
    let mut covered = 0;
    for i in order {
        if i >= N || seen & (1 << i) != 0 {
            return None;
        }
        seen |= 1 << i;
        if s.persisted & (1 << i) != 0 {
            covered = seen;
        }
    }
    Some(s.front & !covered)
}

fn decide<const N: usize>(s: Scope, worlds: [&[[usize; N]]; 4]) -> Decision {
    // Bit zero is the all-covered signature. An empty set is unknown.
    let sets = worlds.map(|orders| {
        orders
            .iter()
            .try_fold(0u16, |bits, &order| {
                missing(s, order).map(|key| bits | (1u16 << key))
            })
            .unwrap_or(0)
    });
    let nested = !sets.contains(&0)
        && [1, 2]
            .iter()
            .all(|&i| sets[0] & !sets[i] == 0 && sets[i] & !sets[3] == 0);
    let mut result = Decision {
        checked: 0,
        gaps: 0,
        unknown: 0,
    };
    for (i, set) in sets.into_iter().enumerate() {
        if nested && (i == 1 || i == 2) {
            continue;
        }
        result.checked |= 1 << i;
        if set == 0 {
            result.unknown |= 1 << i;
        } else if set & !1 != 0 {
            result.gaps |= 1 << i;
        }
    }
    result
}

#[test]
fn coverage_minimal_abc() {
    let s = Scope {
        front: 1,
        persisted: 2,
        terminal: 7,
    };
    let good = [[0, 1, 2]];
    let bad = [[1, 0, 2]];
    assert_eq!(good[0].last(), bad[0].last());
    let d = decide(s, [&good, &bad, &good, &good]);
    assert!(!d.confirmed());
    assert_eq!((d.checked, d.gaps, d.unknown), (15, 2, 0));
    assert_eq!(missing(s, good[0]), Some(0));
    assert_eq!(missing(s, bad[0]), Some(1));
    // Same final writer, no gap when C's version is actually persisted.
    let positive = decide(Scope { persisted: 4, ..s }, [&good, &bad, &good, &good]);
    assert_eq!(positive.checked, 9);
    assert!(positive.confirmed());
}

// Reference for four one-byte writes. Actual transfer order is fed only
// to the original replay engine. FLUSH status is checked at the exact event.
fn concrete4(order: [usize; 4], s: Scope) -> bool {
    let mut events = Vec::new();
    for before in [true, false] {
        for i in 0..4 {
            if (s.front & (1 << i) != 0) == before {
                let id = i + 1;
                events.extend([write(id, 0, "42", false), io(id, id, "origin_write")]);
            }
        }
        if before {
            events.push(control("flush_submit", 5));
        }
    }
    for i in order {
        events.push(transfer(i as u64 + 1, 0, 1));
    }
    for id in [4, 3, 1, 2] {
        events.extend([complete(id, "io_error", 0), mutation_commit(id, id)]);
    }
    let submit = events.len();
    events.push(io(5, 5, "origin_flush"));
    for i in 0..4 {
        if s.persisted & (1 << i) != 0 {
            events.push(persist(i + 1, 0, 1));
        }
    }
    let terminal = events.len();
    events.extend([
        complete(5, "ok", 0),
        mutation_commit(5, 5),
        power_loss(),
        origin(if s.persisted != 0 { "42" } else { "41" }, "1"),
    ]);
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.decision(submit), Some(super::Decision::Accepted));
    if let Some(v) = r.evidence().violation.as_ref() {
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        assert_eq!(v.event_index, terminal as u64);
        false
    } else {
        assert_eq!(r.evidence().outcome, Outcome::Passed);
        true
    }
}

fn verify<const N: usize>(s: Scope, orders: &[[usize; N]], outcomes: &[bool]) -> [usize; 3] {
    let mut counts = [0; 3];
    for (i, &order) in orders.iter().enumerate() {
        // Independent target-wise oracle, searching the suffix from each
        // required transfer rather than computing a cumulative covered set.
        let mut gaps = 0u8;
        for (pos, &writer) in order.iter().enumerate() {
            if s.front & (1 << writer) != 0
                && !order[pos..]
                    .iter()
                    .any(|&later| s.persisted & (1 << later) != 0)
            {
                gaps |= 1 << writer;
            }
        }
        assert_eq!(missing(s, order), Some(gaps));
        assert_eq!(outcomes[i], gaps == 0);
        for (j, &other) in orders.iter().enumerate() {
            let pair = [order, other];
            let a = &orders[i..=i];
            let b = &orders[j..=j];
            // Missing a failing middle is possible in the first layout.
            // The second layout always has nested concrete order sets.
            for worlds in [[a, b, a, a], [a, a, &pair[..], &pair[..]]] {
                let verdict = decide(s, worlds);
                let direct = outcomes[i] && outcomes[j];
                assert_eq!(verdict.confirmed(), direct);
                assert_eq!(verdict.unknown, 0);
                if verdict.checked == 9 {
                    counts[0] += 1;
                } else {
                    assert_eq!(verdict.checked, 15);
                    counts[1] += 1;
                }
                if order[N - 1] == other[N - 1]
                    && outcomes[i]
                    && !outcomes[j]
                    && worlds[3].len() == 1
                {
                    assert_eq!(verdict.checked, 15);
                    assert_eq!(verdict.gaps, 2);
                    counts[2] += 1;
                }
            }
        }
    }
    counts
}

#[test]
fn coverage_three_writers() {
    let mut counts = [0usize; 3];
    for front in 1..8 {
        for persisted in 0..8 {
            let s = Scope {
                front,
                persisted,
                terminal: 7,
            };
            let concrete = PERM25.map(|o| concrete25(o, front, persisted));
            let tally = verify(s, &PERM25, &concrete);
            for i in 0..3 {
                counts[i] += tally[i];
            }
        }
    }
    assert_eq!(counts[0] + counts[1], 4032);
    assert!(counts[2] > 0);
    println!("three checked endpoints / direct / last-only misses: {counts:?}");
}

#[test]
fn coverage_four_writers() {
    let mut orders = Vec::new();
    for d in 0..4 {
        for abc in PERM25 {
            let mut v = abc.to_vec();
            v.insert(d, 3);
            orders.push(<[usize; 4]>::try_from(v).unwrap());
        }
    }
    let mut counts = [0usize; 3];
    // Include two independent obligations and several possible durable versions.
    for (front, persisted) in [(1, 2), (5, 2), (5, 10), (15, 8)] {
        let s = Scope {
            front,
            persisted,
            terminal: 15,
        };
        let concrete = orders.iter().map(|&o| concrete4(o, s)).collect::<Vec<_>>();
        let tally = verify(s, &orders, &concrete);
        for i in 0..3 {
            counts[i] += tally[i];
        }
    }
    assert_eq!(counts[0] + counts[1], 4608);
    assert!(counts[2] > 0);
    println!("four checked endpoints / direct / last-only misses: {counts:?}");
}

#[test]
fn coverage_invalid_or_missing_input_holds() {
    let good = [[0, 1, 2]];
    let s = Scope {
        front: 1,
        persisted: 2,
        terminal: 7,
    };
    for bad in [
        &[][..],
        &[[0, 0, 2]][..],
        &[[0, 3, 2]][..],
        &[[0, 1, 2], [1, 1, 2]][..],
    ] {
        let d = decide(s, [&good, &good, bad, &good]);
        assert_eq!((d.checked, d.unknown), (15, 4));
        assert!(!d.confirmed());
    }
    for bad in [
        Scope { terminal: 6, ..s },
        Scope { persisted: 8, ..s },
        Scope { front: 8, ..s },
    ] {
        let d = decide(bad, [&good; 4]);
        assert_eq!(d.unknown, 15);
        assert!(!d.confirmed());
    }
}

#[path = "range_coverage.rs"]
mod range_coverage;
