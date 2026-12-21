//! Synthetic two-source control. A claimed separation of sources is a
//! fixture assumption, not evidence of real independent failure domains.
use super::{Decision, *};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Snapshot,
    Position,
}
#[derive(Clone, Copy)]
struct Record {
    origin: Origin,
    receipt: Receipt,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Result96 {
    Pass,
    Gap,
    Absent,
    WrongTarget,
    Conflict,
    Unverified,
}

fn snapshot(o: Order, run: usize, m: usize, flush: Key) -> Record {
    let (w, b) = match m {
        8 => (ID, 0),
        16 => (ID, 1),
        32 => (LATER, 1),
        _ => unreachable!(),
    };
    let receipt = source(o, run)
        .into_iter()
        .find(|r| {
            r.subject
                == Subject {
                    run,
                    write: w,
                    byte: b,
                    flush,
                }
        })
        .unwrap();
    Record {
        origin: Origin::Snapshot,
        receipt,
    }
}
// Unlike source A, B compares positions and never consumes A's output.
fn position(o: Order, run: usize, m: usize, end: usize) -> Record {
    let (event, write, byte) = match m {
        8 => (H, WRITES[0], 0),
        16 => (T, WRITES[0], 1),
        32 => (N, WRITES[1], 1),
        _ => unreachable!(),
    };
    let mut index = [usize::MAX; 5];
    for (i, e) in o.into_iter().enumerate() {
        assert_eq!(index[e], usize::MAX);
        index[e] = i;
    }
    let subject = Subject {
        run,
        write,
        byte,
        flush: BARRIERS[end - F1_END],
    };
    Record {
        origin: Origin::Position,
        receipt: Receipt {
            subject,
            prior: index[event] < index[end],
        },
    }
}
fn compare(run: usize, m: usize, known: usize, records: &[Record], separate: bool) -> Result96 {
    use Result96::*;
    if !separate {
        return Unverified;
    }
    if records.is_empty() {
        return Absent;
    }
    let receipts: Vec<_> = records.iter().map(|r| r.receipt).collect();
    let v = assess(run, m, known, &receipts);
    if v == Decision::WrongSubject {
        return WrongTarget;
    }
    if v == Decision::Conflict {
        return Conflict;
    }
    if records.len() != 2 || records[0].origin == records[1].origin {
        return Absent;
    }
    match v {
        Decision::Pass => Pass,
        Decision::Gap => Gap,
        _ => Absent,
    }
}

#[test]
fn two_observers_single_and_common_faults() {
    use Result96::*;
    let mut sums = [[0usize; 6]; 13];
    let mut lineage = lineage97::Audit::default();
    let names = [
        "correct",
        "wrong_A",
        "wrong_B",
        "common_unseen",
        "common_known",
        "missing_A",
        "missing_B",
        "missing_both",
        "copy_A",
        "internal_conflict",
        "foreign_A",
        "foreign_B",
        "foreign_both",
    ];
    let mut seen = BTreeSet::new();
    for (case, line) in include_str!("../../fixtures/adjacent94.csv")
        .lines()
        .skip(1)
        .enumerate()
    {
        let f: Vec<_> = line.split(',').collect();
        assert!(seen.insert(f[..12].join(",")));
        let m = f[7].parse().unwrap();
        let known = f[8].parse().unwrap();
        let order = |col: usize| -> Order {
            std::array::from_fn(|i| {
                b"HTN12"
                    .iter()
                    .position(|&e| e == f[col].as_bytes()[i])
                    .unwrap()
            })
        };
        for side in 0..2 {
            let run = 2 * case + side;
            let o = order(12 + side);
            let mut faulty = o;
            let event = match m {
                8 => H,
                16 => T,
                32 => N,
                _ => unreachable!(),
            };
            let pos = |e| o.iter().position(|&x| x == e).unwrap();
            assert_eq!(pos(event).abs_diff(pos(F1_END)), 1);
            faulty.swap(pos(event), pos(F1_END));
            assert_eq!(faulty, order(13 - side));
            lineage.check(run, m, known, o, faulty);
            let a = snapshot(o, run, m, FLUSH);
            let b = position(o, run, m, F1_END);
            let x = snapshot(faulty, run, m, FLUSH);
            let y = position(faulty, run, m, F1_END);
            assert_eq!(a.receipt.prior, b.receipt.prior);
            assert_ne!(a.receipt.prior, x.receipt.prior);
            assert_eq!(x.receipt.prior, y.receipt.prior);
            let c = snapshot(o, run, m, BARRIERS[1]);
            let d = position(o, run, m, F2_END);
            let real = [Pass, Gap][side];
            let inverse = [Gap, Pass][side];
            for (id, (reports, separate, expected)) in [
                (vec![a, b], true, real),
                (vec![x, b], true, Conflict),
                (vec![a, y], true, Conflict),
                (vec![x, y], true, inverse),
                (vec![x, y], false, Unverified),
                (vec![b], true, Absent),
                (vec![a], true, Absent),
                (vec![], true, Absent),
                (vec![a, a], true, Absent),
                (vec![a, x, b], true, Conflict),
                (vec![c, b], true, WrongTarget),
                (vec![a, d], true, WrongTarget),
                (vec![c, d], true, WrongTarget),
            ]
            .into_iter()
            .enumerate()
            {
                let result = compare(run, m, known, &reports, separate);
                assert_eq!(result, expected);
                let mut reversed = reports;
                reversed.reverse();
                assert_eq!(compare(run, m, known, &reversed, separate), result);
                assert_eq!(compare(run, m, known, &reversed, false), Unverified);
                let slot = match result {
                    Pass if side == 0 => 0,
                    Gap if side == 1 => 1,
                    Pass => 2,
                    Gap => 3,
                    _ => 4,
                };
                sums[id][slot] += 1;
                if id >= 10 && c.receipt.prior == a.receipt.prior {
                    sums[id][5] += 1;
                }
            }
        }
    }
    assert_eq!(seen.len(), 1580);
    lineage.report();
    for (id, a) in sums.iter().enumerate() {
        assert_eq!(a[..5].iter().sum::<usize>(), 3160);
        if id >= 10 {
            assert_eq!(a[5], 1580);
        }
        println!(
            "DUO96,{},{},{},{},{},{},{}",
            names[id], a[0], a[1], a[2], a[3], a[4], a[5]
        );
    }
}

#[path = "lineage97.rs"]
mod lineage97;
