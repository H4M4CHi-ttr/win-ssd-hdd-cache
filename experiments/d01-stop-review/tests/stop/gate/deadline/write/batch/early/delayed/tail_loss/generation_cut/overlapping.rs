//! Each request names the same 1024 bytes. Two 512-byte units can be applied
//! independently. Absolute application ordinals are not completion ordinals.
use super::*;
const OWNERS: [Ticket; 3] = [B, Ticket { parent: 8, ..B }, Ticket { parent: 9, ..B }];
const HALF: usize = SIZE / 2;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Record {
    owner: Ticket,
    offset: usize,
    version: u64,
}
#[derive(Clone)]
struct Log {
    session: u64,
    base: u64,
    sealed: Option<usize>,
    loss: bool,
    rows: Vec<Record>,
}
struct Observed {
    per_request: [Lower; 3],
    image: [u8; SIZE],
    latest: [u64; 2],
    log: Log,
}
fn simulate(schedule: &[(usize, usize)], values: [u8; 3]) -> Observed {
    let mut per_request = OWNERS.map(|owner| Lower {
        owner,
        closed: false,
        effects: vec![],
        image: [0x31; SIZE],
    });
    let mut image = [0x31; SIZE];
    let mut latest = [OLD; 2];
    let mut rows = vec![];
    for (i, &(owner, unit)) in schedule.iter().enumerate() {
        let offset = unit * HALF;
        per_request[owner].apply(offset, HALF, values[owner]);
        image[offset..offset + HALF].fill(values[owner]);
        latest[unit] = ISSUE + i as u64;
        rows.push(Record {
            owner: OWNERS[owner],
            offset,
            version: latest[unit],
        });
    }
    for l in &mut per_request {
        l.closed = true;
    }
    Observed {
        per_request,
        image,
        latest,
        log: Log {
            session: SESSION,
            base: BASE,
            sealed: Some(rows.len()),
            loss: false,
            rows,
        },
    }
}

// Separate the owner/range claim from the per-range order claim.
// The closed log covers all three issued identities, including zero-effect errors.
#[derive(Debug, PartialEq)]
struct Attribution {
    units: [u8; 3],
    last: Option<[Option<usize>; 2]>,
}
fn audit(log: &Log, ordered: bool) -> Option<Attribution> {
    if log.session != SESSION || log.base != BASE || log.loss || log.sealed != Some(log.rows.len())
    {
        return None;
    }
    let mut units = [0u8; 3];
    let mut latest = [None; 2];
    let mut rows = log.rows.clone();
    if ordered {
        rows.sort_by_key(|r| r.version);
    }
    for (i, r) in rows.iter().enumerate() {
        let owner = OWNERS.iter().position(|&id| id == r.owner)?;
        let unit = match r.offset {
            0 => 0,
            HALF => 1,
            _ => return None,
        };
        if units[owner] & (1 << unit) != 0 {
            return None;
        }
        units[owner] |= 1 << unit;
        if ordered {
            if r.version != ISSUE + i as u64 {
                return None;
            }
            latest[unit] = Some(owner);
        }
    }
    Some(Attribution {
        units,
        last: ordered.then_some(latest),
    })
}

#[test]
fn same_final_image_generations_and_completions_hide_different_partial_writes() {
    // The same failed completions report zero and C overwrites both units.
    let values = [0x42, 0x42, 0x43];
    let x = simulate(&[(0, 0), (1, 1), (2, 0), (2, 1)], values);
    let y = simulate(&[(1, 0), (0, 1), (2, 0), (2, 1)], values);
    assert_eq!(x.image, y.image);
    assert_eq!(x.latest, y.latest);
    assert_eq!(
        x.log
            .rows
            .iter()
            .map(|r| (r.version, r.offset))
            .collect::<Vec<_>>(),
        y.log
            .rows
            .iter()
            .map(|r| (r.version, r.offset))
            .collect::<Vec<_>>()
    );
    assert_eq!(audit(&x.log, true).unwrap().units, [1, 2, 3]);
    assert_eq!(audit(&y.log, true).unwrap().units, [2, 1, 3]);
    assert_ne!(x.per_request[0].effects, y.per_request[0].effects);
    assert_eq!(
        audit(&x.log, true).unwrap().last,
        audit(&y.log, true).unwrap().last
    );
}

#[test]
fn unordered_receipts_distinguish_coverage_but_not_order() {
    let x = simulate(&[(0, 0), (1, 0), (1, 1), (0, 1)], [0x42; 3]);
    let y = simulate(&[(1, 0), (0, 0), (0, 1), (1, 1)], [0x42; 3]);
    assert_eq!(x.image, y.image);
    assert_eq!(x.latest, y.latest);
    let unordered = audit(&x.log, false).unwrap();
    assert_eq!(unordered, audit(&y.log, false).unwrap());
    assert_eq!(unordered.units, [3, 3, 0]);
    assert_eq!(unordered.last, None);
    assert_eq!(audit(&x.log, true).unwrap().last, Some([Some(1), Some(0)]));
    assert_eq!(audit(&y.log, true).unwrap().last, Some([Some(0), Some(1)]));
}

#[test]
fn check_identity_completeness_and_order_independently() {
    let world = simulate(&[(0, 0), (1, 0), (1, 1), (0, 1)], [0x42, 0x43, 0x44]);
    let valid = audit(&world.log, true).unwrap();
    let mut reordered = world.log.clone();
    reordered.rows.reverse();
    assert_eq!(audit(&reordered, true), Some(valid));
    for n in 0..10 {
        let mut bad = world.log.clone();
        match n {
            0 => bad.session += 1,
            1 => bad.base += 1,
            2 => bad.loss = true,
            3 => bad.sealed = None,
            4 => bad.rows[0].owner.epoch += 1,
            5 => bad.rows[1].owner.child += 1,
            6 => bad.rows[0].owner.parent = 99,
            7 => bad.rows[2].offset = 1,
            8 => {
                bad.rows.remove(1);
            }
            _ => bad.rows[1].owner = OWNERS[0],
        }
        assert!(audit(&bad, true).is_none() && audit(&bad, false).is_none());
    }
    // A broken global order cannot justify a last-writer conclusion.
    let mut bad = world.log.clone();
    bad.rows[1].version = ISSUE;
    assert!(audit(&bad, true).is_none());
    assert_eq!(audit(&bad, false).unwrap().last, None);
}

#[test]
fn last_completion_is_not_a_last_writer() {
    for pattern in [
        [(0, 0), (1, 0), (1, 1), (0, 1)],
        [(1, 0), (0, 0), (0, 1), (1, 1)],
    ] {
        let w = simulate(&pattern, [0x42, 0x43, 0x44]);
        let last = audit(&w.log, true).unwrap().last.unwrap();
        for completion in [[0, 1], [1, 0]] {
            assert_ne!(last, [Some(completion[1]); 2]);
            for (unit, owner) in last.iter().enumerate() {
                assert_eq!(w.image[unit * HALF], [0x42, 0x43][owner.unwrap()]);
            }
        }
    }
}

// A separate ordering witness need only compare competitors at the same
// address. Unknown is distinct from no write. Assume complete, bound coverage.
#[derive(Debug, PartialEq)]
enum Winner {
    Unwritten,
    Known(usize),
    Unknown,
}
fn local_order(log: &Log, ranks: &[Option<u64>]) -> Option<[Winner; 2]> {
    audit(log, false)?;
    if ranks.len() != log.rows.len() {
        return None;
    }
    Some(std::array::from_fn(|unit| {
        let mut candidates = log
            .rows
            .iter()
            .zip(ranks)
            .filter(|(r, _)| r.offset == unit * HALF);
        let Some((first, rank)) = candidates.next() else {
            return Winner::Unwritten;
        };
        let mut top = first.owner;
        let mut seen = vec![*rank];
        let mut highest = *rank;
        for (entry, version) in candidates {
            if highest.is_none() || version.is_none() || seen.contains(version) {
                return Winner::Unknown;
            }
            seen.push(*version);
            if *version > highest {
                highest = *version;
                top = entry.owner;
            }
        }
        Winner::Known(OWNERS.iter().position(|&owner| owner == top).unwrap())
    }))
}

#[test]
fn only_contested_units_need_local_order() {
    use Winner::*;
    let mut log = simulate(&[(0, 0), (1, 0), (1, 1), (0, 1)], [0x42; 3]).log;
    for row in &mut log.rows {
        row.version = 0;
    } // no global order
    assert_eq!(
        local_order(&log, &[Some(1), Some(2), Some(1), Some(2)]),
        Some([Known(1), Known(0)])
    );
    for left in [None, Some(1)] {
        assert_eq!(
            local_order(&log, &[Some(1), left, Some(1), Some(2)]),
            Some([Unknown, Known(0)])
        );
    }
    let one = simulate(&[(0, 0)], [0x42; 3]).log;
    assert_eq!(local_order(&one, &[None]), Some([Known(0), Unwritten]));
    log.loss = true;
    assert_eq!(
        local_order(&log, &[Some(1), Some(2), Some(1), Some(2)]),
        None
    );
}

mod variable;
