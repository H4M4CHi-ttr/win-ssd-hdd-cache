//! Three one-byte-to-four-byte writes in a common address space. Intervals
//! are origin-relative [start,end). Apply order is independent of completion.
use super::*;
use std::collections::BTreeSet;

const IDS: [u64; 3] = [7, 2, 5];
type Span = (u64, usize, usize);
type Gaps = Vec<Span>;
struct Evidence {
    front: u8,
    terminal: u8,
    complete: bool,
    effects: Vec<Span>,
    durable: Vec<Span>,
}

impl Evidence {
    fn gaps(&self, order: [usize; 3]) -> Option<Gaps> {
        self.gaps_by(|_, _| Some(order))
    }

    // One position per recorded transfer, including nonadjacent fragments
    // belonging to the same request. Do not sort by parent or address.
    fn fragment_gaps(&self, order: &[usize]) -> Option<Gaps> {
        if order.len() != self.effects.len() {
            return None;
        }
        let mut rank = vec![None; order.len()];
        for (position, &index) in order.iter().enumerate() {
            if rank.get_mut(index)?.replace(position).is_some() {
                return None;
            }
        }
        self.gaps_by(|start, end| {
            let mut positions = [usize::MAX; 3];
            for (i, &(id, l, h)) in self.effects.iter().enumerate() {
                if l <= start && h >= end {
                    let owner = IDS.iter().position(|&v| v == id)?;
                    positions[owner] = rank[i]?;
                }
            }
            let mut local = [0, 1, 2];
            local.sort_by_key(|&owner| positions[owner]);
            Some(local)
        })
    }

    fn gaps_by(&self, order: impl Fn(usize, usize) -> Option<[usize; 3]>) -> Option<Gaps> {
        if !self.complete
            || (self.front | self.terminal) & !7 != 0
            || self.front & !self.terminal != 0
        {
            return None;
        }
        let mut cuts = vec![0, 4];
        for &(id, start, end) in self.effects.iter().chain(&self.durable) {
            if !IDS.contains(&id) || start >= end || end > 4 {
                return None;
            }
            cuts.extend([start, end]);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut ranges: [Gaps; 3] = std::array::from_fn(|_| vec![]);
        for pair in cuts.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            let mask = |records: &[Span]| -> Option<u8> {
                let mut bits = 0;
                for &(id, l, h) in records {
                    if l <= start && h >= end {
                        let bit = 1 << IDS.iter().position(|&i| i == id)?;
                        if bits & bit != 0 {
                            return None;
                        }
                        bits |= bit;
                    }
                }
                Some(bits)
            };
            let active = mask(&self.effects)?;
            let persisted = mask(&self.durable)?;
            if persisted & !active != 0 {
                return None;
            }
            // Inactive writers remain in the permutation but cannot cover
            // or require a byte in this interval.
            let uncovered = missing(
                Scope {
                    front: self.front & active,
                    persisted,
                    terminal: self.terminal,
                },
                order(start, end)?,
            )?;
            for (i, spans) in ranges.iter_mut().enumerate() {
                if uncovered & (1 << i) == 0 {
                    continue;
                }
                if let Some(last) = spans.last_mut() {
                    if last.2 == start {
                        last.2 = end;
                        continue;
                    }
                }
                spans.push((IDS[i], start, end));
            }
        }
        Some(ranges.into_iter().flatten().collect())
    }

    fn decide_ranges(&self, worlds: [&[[usize; 3]]; 4]) -> Decision {
        let sets = worlds.map(|orders| {
            orders
                .iter()
                .map(|&o| self.gaps(o))
                .collect::<Option<BTreeSet<_>>>()
                .unwrap_or_default()
        });
        let nested = sets.iter().all(|s| !s.is_empty())
            && [1, 2]
                .iter()
                .all(|&i| sets[0].is_subset(&sets[i]) && sets[i].is_subset(&sets[3]));
        let mut out = Decision {
            checked: 0,
            gaps: 0,
            unknown: 0,
        };
        for (i, set) in sets.iter().enumerate() {
            if nested && (i == 1 || i == 2) {
                continue;
            }
            out.checked |= 1 << i;
            if set.is_empty() {
                out.unknown |= 1 << i;
            } else if set.iter().any(|g| !g.is_empty()) {
                out.gaps |= 1 << i;
            }
        }
        out
    }
}

fn sample() -> Evidence {
    Evidence {
        front: 1,
        terminal: 7,
        complete: true,
        effects: vec![(7, 0, 2), (2, 0, 2), (5, 0, 2)],
        durable: vec![(2, 0, 1)],
    }
}

// Replay uses actual transfers and persistence operations. No reported
// byte count, expected gap, or prediction is supplied to the oracle.
fn replay(e: &Evidence, order: [usize; 3]) -> bool {
    let mut ops = vec![];
    for before in [true, false] {
        for (i, &id) in IDS.iter().enumerate() {
            if (e.front & (1 << i) != 0) == before {
                ops.extend([write(id, 0, "42424242", false), io(id, id, "origin_write")]);
            }
        }
        if before {
            ops.push(control("flush_submit", 9));
        }
    }
    for i in order {
        for &(id, start, end) in &e.effects {
            if id == IDS[i] {
                ops.push(transfer(id, start as u64, (end - start) as u64));
            }
        }
    }
    for id in [5, 7, 2] {
        ops.extend([complete(id, "io_error", 0), mutation_commit(id, id)]);
    }
    let submit = ops.len();
    ops.push(io(9, 9, "origin_flush"));
    for &(id, start, end) in &e.durable {
        ops.push(persist(id, start as u64, (end - start) as u64));
    }
    let terminal = ops.len();
    ops.extend([complete(9, "ok", 0), mutation_commit(9, 9), power_loss()]);
    let result = run_trace(&trace("41414141", &ops));
    assert_eq!(
        result.decision(submit),
        Some(super::super::Decision::Accepted)
    );
    if let Some(f) = result.evidence().violation.as_ref() {
        assert_eq!(f.code, ViolationCode::FlushNotDurable);
        assert_eq!(f.event_index, terminal as u64);
        false
    } else {
        assert_eq!(result.evidence().outcome, Outcome::Passed);
        true
    }
}

#[test]
fn one_durable_byte_cannot_cover_both() {
    let mut e = sample();
    let abc = [0, 1, 2];
    let coarse = missing(
        Scope {
            front: 1,
            persisted: 2,
            terminal: 7,
        },
        abc,
    );
    assert_eq!(coarse, Some(0)); // deliberate loss of address information
    for (durable, expected) in [
        (vec![(2, 0, 1)], vec![(7, 1, 2)]),
        (vec![(2, 1, 2)], vec![(7, 0, 1)]),
        (vec![(2, 0, 2)], vec![]),
        (vec![(2, 0, 1), (7, 1, 2)], vec![]),
        (vec![(2, 0, 1), (5, 1, 2)], vec![]),
        (vec![], vec![(7, 0, 2)]),
    ] {
        e.durable = durable;
        assert_eq!(e.gaps(abc).unwrap(), expected);
        assert_eq!(replay(&e, abc), expected.is_empty());
    }
    e.durable = vec![(2, 0, 2)];
    assert_eq!(e.gaps([1, 0, 2]).unwrap(), vec![(7, 0, 2)]);
    assert!(!replay(&e, [1, 0, 2]));
    // B is durable on all of its actual transfer, but only touched byte 0.
    e.effects[1] = (2, 0, 1);
    e.durable = vec![(2, 0, 1)];
    assert_eq!(e.gaps(abc).unwrap(), vec![(7, 1, 2)]);
    assert!(!replay(&e, abc));
}

#[test]
fn one_order_must_cover_each_required_byte() {
    let mut e = sample();
    e.durable = vec![(2, 0, 1), (5, 1, 2)];
    let good = [[0, 1, 2]];
    let left = [[1, 0, 2]];
    let right = [[2, 0, 1]];
    assert_eq!(e.gaps(left[0]).unwrap(), vec![(7, 0, 1)]);
    assert_eq!(e.gaps(right[0]).unwrap(), vec![(7, 1, 2)]);
    let d = e.decide_ranges([&good, &left, &right, &good]);
    assert_eq!((d.checked, d.gaps, d.unknown), (15, 6, 0));
    assert!(!d.confirmed());
    // Identical affected request IDs cannot make distinct gaps interchangeable.
    let d = e.decide_ranges([&left, &left, &right, &left]);
    assert_eq!(d.checked, 15);
    let both = [good[0], left[0]];
    let d = e.decide_ranges([&good, &good, &both, &both]);
    assert_eq!((d.checked, d.gaps), (9, 8));
    assert!(e.decide_ranges([&good; 4]).confirmed());
}

#[test]
fn partial_coverage_matches_byte_oracle_and_concrete_replay() {
    let mut runs = 0;
    for front in [1, 3, 7] {
        for bits in 0..16 {
            let mut e = sample();
            e.front = front;
            e.effects = vec![(7, 0, 4), (2, 0, 1), (2, 2, 4), (5, 1, 3)];
            e.durable = [(7, 1, 2), (2, 0, 1), (2, 3, 4), (5, 1, 3)]
                .into_iter()
                .enumerate()
                .filter_map(|(i, span)| (bits & (1 << i) != 0).then_some(span))
                .collect();
            for order in PERM25 {
                let gaps = e.gaps(order).unwrap();
                for i in 0..3 {
                    for byte in 0..4 {
                        let at = |r: &[Span], index: usize| {
                            r.iter()
                                .any(|&(id, l, h)| id == IDS[index] && l <= byte && byte < h)
                        };
                        let pos = order.iter().position(|&x| x == i).unwrap();
                        let need = front & (1 << i) != 0
                            && at(&e.effects, i)
                            && !order[pos..].iter().any(|&j| at(&e.durable, j));
                        assert_eq!(at(&gaps, i), need);
                    }
                }
                assert_eq!(replay(&e, order), gaps.is_empty());
                runs += 1;
            }
        }
    }
    assert_eq!(runs, 288);
}

#[test]
fn incomplete_or_contradictory_ranges_are_not_a_pass() {
    for case in 0..7 {
        let mut e = sample();
        e.durable = vec![(2, 0, 2)];
        match case {
            0 => e.complete = false,
            1 => e.terminal = 6,
            2 => e.effects.push((7, 1, 2)),
            3 => e.durable = vec![(2, 0, 3)],
            4 => e.durable = vec![(99, 0, 2)],
            5 => e.effects[0] = (7, 0, 5),
            _ => e.durable.push((2, 0, 1)),
        }
        assert_eq!(e.decide_ranges([&[[0, 1, 2]]; 4]).unknown, 15);
    }
}

fn interleaved() -> Evidence {
    Evidence {
        front: 1,
        terminal: 3,
        complete: true,
        effects: vec![(7, 0, 1), (2, 0, 2), (7, 1, 2)],
        durable: vec![(2, 0, 2)],
    }
}
#[test]
fn interrupted_write_has_a_gap_neither_parent_order_can_express() {
    let e = interleaved();
    let suffix = vec![(7, 1, 2)];
    assert_eq!(e.gaps([0, 1, 2]), Some(vec![]));
    assert_eq!(e.gaps([1, 0, 2]), Some(vec![(7, 0, 2)]));
    assert_eq!(e.fragment_gaps(&[0, 1, 2]), Some(suffix));
}

// Separate reference: apply only actual transfers in the specified order.
// One parent and one accepted lower I/O per request, with repeated transfers.
fn replay_fragments(e: &Evidence, order: &[usize], complete_a_first: bool) -> bool {
    let mut ops = Vec::new();
    for before in [true, false] {
        for (i, &id) in IDS[..2].iter().enumerate() {
            if (e.front & (1 << i) != 0) == before {
                ops.extend([write(id, 0, "4242", false), io(id, id, "origin_write")]);
            }
        }
        if before {
            ops.push(control("flush_submit", 9));
        }
    }
    for &index in order {
        let (id, start, end) = e.effects[index];
        ops.push(transfer(id, start as u64, (end - start) as u64));
    }
    for id in if complete_a_first { [7, 2] } else { [2, 7] } {
        ops.extend([complete(id, "io_error", 0), mutation_commit(id, id)]);
    }
    let submit = ops.len();
    ops.push(io(9, 9, "origin_flush"));
    for &(id, start, end) in &e.durable {
        ops.push(persist(id, start as u64, (end - start) as u64));
    }
    let confirmation = ops.len();
    ops.extend([complete(9, "ok", 0), mutation_commit(9, 9), power_loss()]);
    let result = run_trace(&trace("4141", &ops));
    assert_eq!(
        result.decision(submit),
        Some(super::super::Decision::Accepted)
    );
    if let Some(f) = result.evidence().violation.as_ref() {
        assert_eq!(f.code, ViolationCode::FlushNotDurable);
        assert_eq!(f.event_index, confirmation as u64);
        false
    } else {
        assert_eq!(result.evidence().outcome, Outcome::Passed);
        true
    }
}

#[test]
fn interrupted_write_matches_byte_versions_and_flush_replay() {
    let mut e = interleaved();
    let mut runs = 0;
    for front in 1..=3 {
        e.front = front;
        for mask in 0..16 {
            // A and B can each persist either byte independently.
            e.durable = [(7, 0, 1), (7, 1, 2), (2, 0, 1), (2, 1, 2)]
                .into_iter()
                .enumerate()
                .filter_map(|(i, span)| (mask & (1 << i) != 0).then_some(span))
                .collect();
            for order in PERM25 {
                let gaps = e.fragment_gaps(&order).unwrap();
                // Independent byte oracle using the actual position of each event.
                let mut version = [[0; 2]; 2];
                for (i, &event) in order.iter().enumerate() {
                    match event {
                        0 => version[0][0] = i + 1,
                        1 => version[1] = [i + 1; 2],
                        2 => version[0][1] = i + 1,
                        _ => unreachable!(),
                    }
                }
                for byte in 0..2 {
                    let latest = (0..2)
                        .filter(|&w| mask & (1 << (2 * w + byte)) != 0)
                        .map(|w| version[w][byte])
                        .max()
                        .unwrap_or(0);
                    for w in 0..2 {
                        let need = front & (1 << w) != 0 && version[w][byte] > latest;
                        assert_eq!(
                            gaps.iter()
                                .any(|&(id, l, h)| id == IDS[w] && l <= byte && byte < h),
                            need
                        );
                    }
                }
                for first in [true, false] {
                    assert_eq!(replay_fragments(&e, &order, first), gaps.is_empty());
                    runs += 1;
                }
            }
        }
    }
    assert_eq!(runs, 576);
}

#[test]
fn interrupted_write_reverse_and_repair_controls() {
    let mut e = interleaved();
    for (order, gap) in [
        ([0, 2, 1], vec![]),
        ([1, 0, 2], vec![(7, 0, 2)]),
        ([0, 1, 2], vec![(7, 1, 2)]),
        ([2, 1, 0], vec![(7, 0, 1)]),
    ] {
        assert_eq!(e.fragment_gaps(&order), Some(gap.clone()));
        assert_eq!(replay_fragments(&e, &order, true), gap.is_empty());
    }
    e.durable.push((7, 0, 1));
    assert_eq!(e.fragment_gaps(&[0, 1, 2]), Some(vec![(7, 1, 2)]));
    assert!(!replay_fragments(&e, &[0, 1, 2], true));
    e.durable[1] = (7, 1, 2);
    assert_eq!(e.fragment_gaps(&[0, 1, 2]), Some(vec![]));
    assert!(replay_fragments(&e, &[0, 1, 2], true));
}

#[test]
fn interrupted_write_invalid_permutations_hold() {
    let mut e = interleaved();
    for bad in [&[0, 1][..], &[0, 1, 1], &[0, 1, 3], &[0, 1, 2, 0]] {
        assert_eq!(e.fragment_gaps(bad), None);
    }
    e.effects[0] = (7, 0, 2);
    assert_eq!(e.fragment_gaps(&[0, 1, 2]), None);
    e = interleaved();
    e.complete = false;
    assert_eq!(e.fragment_gaps(&[0, 1, 2]), None);
}

#[path = "partial_order.rs"]
mod partial_order;
