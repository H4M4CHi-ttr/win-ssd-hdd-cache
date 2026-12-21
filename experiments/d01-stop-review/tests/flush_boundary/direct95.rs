//! Separate synthetic receipt source. It sees scheduled events, not
//! replay47's verdict, calibration cuts, projected rows or the other status.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Subject {
    run: usize,
    write: Key,
    byte: usize,
    flush: Key,
}
#[derive(Clone, Copy)]
struct Receipt {
    subject: Subject,
    prior: bool,
}

#[derive(PartialEq, Eq, Debug)]
enum Decision {
    Pass,
    Gap,
    Missing,
    Conflict,
    WrongSubject,
}

fn source(order: Order, run: usize) -> Vec<Receipt> {
    let mut persisted = vec![];
    let mut log = vec![];
    for e in order {
        match e {
            H => persisted.push((WRITES[0], 0)),
            T => persisted.push((WRITES[0], 1)),
            N => persisted.push((WRITES[1], 1)),
            F1_END | F2_END => {
                let flush = BARRIERS[e - F1_END];
                for (write, byte) in [(WRITES[0], 0), (WRITES[0], 1), (WRITES[1], 1)] {
                    log.push(Receipt {
                        subject: Subject {
                            run,
                            write,
                            byte,
                            flush,
                        },
                        prior: persisted.contains(&(write, byte)),
                    });
                }
            }
            _ => unreachable!(),
        }
    }
    log
}

fn assess(run: usize, missing: usize, known: usize, receipts: &[Receipt]) -> Decision {
    use self::Decision::*;
    let (write, byte) = match missing {
        8 => (ID, 0),
        16 => (ID, 1),
        32 => (LATER, 1),
        _ => return WrongSubject,
    };
    let required = Subject {
        run,
        write,
        byte,
        flush: FLUSH,
    };
    let Some(r) = receipts.first() else {
        return Missing;
    };
    if receipts.iter().any(|x| x.subject != required) {
        return WrongSubject;
    }
    if known & !(56 ^ missing) != 0 || receipts.iter().any(|x| x.prior != r.prior) {
        return Conflict;
    }
    let before = known | if r.prior { missing } else { 0 };
    if before & 8 != 0 && before & 48 != 0 {
        Pass
    } else {
        Gap
    }
}

#[test]
fn same_history_with_and_without_independent_receipt() {
    use self::Decision::*;
    let mut stats = [[0usize; 8]; 3];
    let mut unique = BTreeSet::new();
    for (case, line) in include_str!("../../fixtures/adjacent94.csv")
        .lines()
        .skip(1)
        .enumerate()
    {
        let f: Vec<_> = line.split(',').collect();
        assert!(unique.insert(f[..12].join(",")));
        let m = f[7].parse::<usize>().unwrap();
        let known = f[8].parse::<usize>().unwrap();
        let j = [8usize, 16, 32].iter().position(|&bit| bit == m).unwrap();
        let mut later = None;
        for side in 0..2 {
            let run = case * 2 + side;
            let bytes = f[12 + side].as_bytes();
            assert_eq!(bytes.len(), 5);
            let order: Order =
                std::array::from_fn(|i| b"HTN12".iter().position(|&b| b == bytes[i]).unwrap());
            assert_eq!(order.iter().copied().collect::<BTreeSet<_>>().len(), 5);
            let log = source(order, run);
            let r = log
                .iter()
                .filter(|x| x.subject.flush == BARRIERS[0])
                .nth(j)
                .copied()
                .unwrap();
            let other = log
                .iter()
                .filter(|x| x.subject.flush == BARRIERS[1])
                .nth(j)
                .copied()
                .unwrap();
            if let Some(v) = later {
                assert_eq!(v, other.prior);
            }
            later = Some(other.prior);
            let decide = |data: &[Receipt]| assess(run, m, known, data);
            let expected = if side == 0 { Pass } else { Gap };
            assert_eq!(decide(&[r]), expected);
            assert_eq!(decide(&[]), Missing);
            let opposite = Receipt {
                prior: !r.prior,
                ..r
            };
            assert_eq!(decide(&[opposite, r]), Conflict);
            assert_eq!(decide(&[r, opposite]), Conflict);
            assert_eq!(decide(&[other]), WrongSubject);
            assert_eq!(decide(&[r, other]), WrongSubject);
            let stale = Receipt {
                subject: Subject {
                    run: run ^ 1,
                    ..r.subject
                },
                ..r
            };
            assert_eq!(decide(&[stale]), WrongSubject);
            let mut wrong = r;
            wrong.subject.flush.generation += 1;
            assert_eq!(decide(&[wrong]), WrongSubject);
            let mut wrong_byte = r;
            wrong_byte.subject.byte ^= 1;
            assert_eq!(decide(&[wrong_byte]), WrongSubject);
            let mut wrong_version = r;
            wrong_version.subject.write = if j == 2 { ID } else { LATER };
            assert_eq!(decide(&[wrong_version]), WrongSubject);
            // Boundary: a lone incorrect but perfectly mislabelled receipt
            // cannot be distinguished from a legitimate opposite history.
            assert_eq!(decide(&[opposite]), if side == 0 { Gap } else { Pass });
            let a = &mut stats[j];
            a[side] += 1;
            for n in &mut a[2..5] {
                *n += 1;
            }
            a[5] += usize::from(other.prior == r.prior);
            a[6] += usize::from(other.prior != r.prior);
            a[7] += usize::from(side == 1 && other.prior && !r.prior);
        }
    }
    assert_eq!(unique.len(), 1580);
    for (j, a) in stats.iter().enumerate() {
        let cases = [1073, 222, 285][j];
        assert_eq!(
            a[..7],
            [cases, cases, cases * 2, cases * 2, cases * 2, cases, cases]
        );
        println!(
            "DIR95,{},{}",
            8 << j,
            a.iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
    }
}

#[path = "dual96.rs"]
mod dual96;
