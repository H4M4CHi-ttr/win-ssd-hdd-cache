//! W10 affects both bytes despite reporting zero. W12 replaces one byte.
//! F1 needs W10 on both positions. F2 also requires W12 on the selected byte.
use super::*;
fn partial(log: Vec<String>, offset: usize, same: bool) -> Pending {
    let mut p = Pending::new(log, Some(3));
    assert!(p.confirm_issue(ID) && p.receive(ID, FAILED) && p.dispatch_flush());
    let byte = if same { ["44", "45"][offset] } else { "46" };
    let l = &mut p.window.log;
    l.extend([
        write(12, offset as u64, byte, false),
        io(12, 12, "origin_write"),
        transfer(12, 0, 1),
        control("flush_submit", 13),
        io(14, 13, "origin_flush"),
    ]);
    let wait = l.len() - 1;
    l.extend([
        complete(12, "ok", 1),
        mutation_commit(12, 12),
        io(13, 13, "origin_flush"),
    ]);
    let r = run_trace(&trace("4141", l));
    assert_eq!(r.decision(wait), Some(D::Pending));
    assert_eq!(r.decision(l.len() - 1), Some(D::Accepted));
    assert_eq!(r.evidence().pending_ios, 2);
    assert!(r.evidence().violation.is_none());
    p
}

// Closed per-barrier evidence through the actual terminal ordinal. Each
// persistence record names its source version and original byte address.
#[derive(Clone, Debug)]
struct Snapshot46 {
    barrier: Key,
    at: u8,
    complete: bool,
    required: Vec<Version>,
    saved: Vec<(Version, u8)>,
}
#[derive(Debug, PartialEq)]
enum Check {
    Hold,
    Covered,
    Missing(Vec<Version>),
}
fn versions(offset: usize) -> [Version; 3] {
    [
        V1,
        Version { offset: 1, ..V1 },
        Version {
            offset: offset as u8,
            ..V2
        },
    ]
}
fn snapshot46(offset: usize, i: usize, at: u8, times: [Option<u8>; 3]) -> Snapshot46 {
    let v = versions(offset);
    Snapshot46 {
        barrier: BARRIERS[i],
        at,
        complete: true,
        required: v[..2 + i].to_vec(),
        saved: v
            .into_iter()
            .zip(times)
            .filter_map(|(src, t)| t.filter(|&x| x < at).map(|x| (src, x)))
            .collect(),
    }
}
fn assess_cut(
    offset: usize,
    i: usize,
    terminal: Option<(Key, u8, bool)>,
    receipt: Option<&Snapshot46>,
) -> Check {
    let (Some((key, cut, true)), Some(s)) = (terminal, receipt) else {
        return Check::Hold;
    };
    let all = versions(offset);
    if key != BARRIERS[i]
        || key != s.barrier
        || cut != s.at
        || cut <= 4
        || !s.complete
        || s.required != all[..2 + i]
    {
        return Check::Hold;
    }
    let mut latest = [0u8; 2];
    for (k, &(src, when)) in s.saved.iter().enumerate() {
        if !all.contains(&src)
            || when <= src.applied
            || when >= cut
            || s.saved[..k]
                .iter()
                .any(|&(other, t)| other == src || t == when)
        {
            return Check::Hold;
        }
        let slot = &mut latest[src.offset as usize];
        *slot = (*slot).max(src.applied);
    }
    let gaps: Vec<_> = s
        .required
        .iter()
        .copied()
        .filter(|v| latest[v.offset as usize] < v.applied)
        .collect();
    if gaps.is_empty() {
        Check::Covered
    } else {
        Check::Missing(gaps)
    }
}

#[test]
fn two_persisted_bytes_can_still_miss_one() {
    trial(|log| {
        let p = partial(log, 1, true);
        let [head, tail, new] = versions(1);
        for (times, want) in [
            (
                [None, Some(6), Some(5)],
                [Check::Missing(vec![head]), Check::Missing(vec![head])],
            ),
            (
                [Some(7), Some(6), None],
                [Check::Covered, Check::Missing(vec![new])],
            ),
            ([Some(7), None, Some(5)], [Check::Covered, Check::Covered]),
            (
                [Some(7), None, None],
                [Check::Missing(vec![tail]), Check::Missing(vec![tail, new])],
            ),
        ] {
            for i in 0..2 {
                let s = snapshot46(1, i, 8, times);
                assert_eq!(
                    assess_cut(1, i, Some((BARRIERS[i], 8, true)), Some(&s)),
                    want[i]
                );
            }
        }
        let mut l = p.window.log.clone();
        l.extend([persist(10, 1, 1), persist(12, 0, 1)]);
        let index = l.len();
        l.extend(result(11, true));
        let r = run_trace(&trace("4141", &l));
        let v = r.evidence().violation.as_ref().unwrap();
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        assert_eq!(v.event_index, index as u64);
        off(p.window)
    });
}

#[test]
fn future_wrong_or_incomplete_receipts_do_not_fill_a_hole() {
    // F1 at 8 was missing the tail. The newer tail became durable at 9.
    let times = [Some(7), None, Some(9)];
    let f1 = snapshot46(1, 0, 8, times);
    let f2 = snapshot46(1, 1, 12, times);
    let done = Some((FLUSH, 8, true));
    assert_eq!(
        assess_cut(1, 0, done, Some(&f1)),
        Check::Missing(vec![versions(1)[1]])
    );
    assert_eq!(
        assess_cut(1, 1, Some((F2_KEY, 12, true)), Some(&f2)),
        Check::Covered
    );
    assert_eq!(assess_cut(1, 0, done, Some(&f2)), Check::Hold);
    assert_eq!(assess_cut(1, 0, None, Some(&f1)), Check::Hold);
    assert_eq!(assess_cut(1, 0, done, None), Check::Hold);
    for case in 0..8 {
        let mut bad = f1.clone();
        match case {
            0 => bad.saved = f2.saved.clone(),
            1 => bad.complete = false,
            2 => bad.saved[0].0.writer.generation += 1,
            3 => bad.saved.push(bad.saved[0]),
            4 => bad.saved[0].0.offset = 2,
            5 => bad.saved[0].1 = 8,
            6 => bad.required.pop().map(|_| ()).unwrap(),
            _ => bad.saved[0].0.writer.binding.link += 1,
        }
        assert_eq!(assess_cut(1, 0, done, Some(&bad)), Check::Hold);
    }
}

#[test]
fn both_cuts_match_replay_with_one_byte_replaced() {
    let mut runs = 0;
    for offset in 0..2 {
        for same in [false, true] {
            trial(|log| {
                let p = partial(log, offset, same);
                for head in [None, Some(7), Some(11)] {
                    for tail in [None, Some(6), Some(10)] {
                        for new in [None, Some(5), Some(9)] {
                            let times = [head, tail, new];
                            for first in 0..2 {
                                for ok in
                                    [[true, true], [true, false], [false, true], [false, false]]
                                {
                                    let mut l = p.window.log.clone();
                                    let mut violation = None;
                                    let mut bytes = [0x42, 0x43];
                                    let mut have = [false; 3];
                                    for tick in 5..=12 {
                                        for part in 0..3 {
                                            if times[part] != Some(tick) {
                                                continue;
                                            }
                                            have[part] = true;
                                            if part == 2 {
                                                l.push(persist(12, 0, 1));
                                                bytes[offset] =
                                                    if same { [0x44, 0x45][offset] } else { 0x46 };
                                            } else {
                                                l.push(persist(10, part as u64, 1));
                                                if part != offset || !have[2] {
                                                    bytes[part] = [0x44, 0x45][part];
                                                }
                                            }
                                        }
                                        if tick != 8 && tick != 12 {
                                            continue;
                                        }
                                        let i = if tick == 8 { first } else { 1 - first };
                                        let s = snapshot46(offset, i, tick, times);
                                        let verdict = assess_cut(
                                            offset,
                                            i,
                                            Some((BARRIERS[i], tick, ok[i])),
                                            Some(&s),
                                        );
                                        // Direct address oracle independent of version ordering.
                                        let mut missing = vec![];
                                        for k in 0..2 + i {
                                            if !have[k] && !(k == offset && have[2]) {
                                                missing.push(versions(offset)[k]);
                                            }
                                        }
                                        let expected = if !ok[i] {
                                            Check::Hold
                                        } else if missing.is_empty() {
                                            Check::Covered
                                        } else {
                                            Check::Missing(missing)
                                        };
                                        assert_eq!(verdict, expected);
                                        if matches!(verdict, Check::Missing(_)) {
                                            violation.get_or_insert(l.len());
                                        }
                                        l.extend(result(BARRIERS[i].child, ok[i]));
                                    }
                                    l.extend([
                                        power_loss(),
                                        origin(&format!("{:02x}{:02x}", bytes[0], bytes[1]), "11"),
                                    ]);
                                    let replay = run_trace(&trace("4141", &l));
                                    if let Some(at) = violation {
                                        let v = replay.evidence().violation.as_ref().unwrap();
                                        assert_eq!(v.event_index, at as u64);
                                        assert_eq!(v.code, ViolationCode::FlushNotDurable);
                                    } else {
                                        assert_eq!(
                                            replay.evidence().outcome,
                                            Outcome::Passed,
                                            "{:?}",
                                            replay.evidence()
                                        );
                                    }
                                    runs += 1;
                                }
                            }
                        }
                    }
                }
                off(p.window)
            });
        }
    }
    assert_eq!(runs, 864);
}

#[path = "uncertain_cut.rs"]
mod uncertain_cut;
