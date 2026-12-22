//! Model missing evidence as an unavailable comparison, never an answer.
//! Branch selection sees the surviving histories and availability only.
use super::*;
const ALL: usize = 63;

fn classify(m: &Model, p: Pool) -> usize {
    match m.outcome(p).expect("nonempty history set") {
        [Some(_), Some(_)] => 0,
        [Some(_), None] => 1,
        [None, Some(_)] => 2,
        [None, None] => 3,
    }
}

fn recover(
    m: &Model,
    mut p: Pool,
    mut available: usize,
    mut read: impl FnMut(usize) -> bool,
) -> Pool {
    while !m.settled(p) {
        // Prefer informative comparisons resolving more individual outcomes.
        // A branch without immediate progress may enable a later comparison.
        let next = (0..6)
            .filter(|k| available & (1 << k) != 0)
            .filter(|&k| !m.split(p, k).contains(&0))
            .min_by_key(|&k| {
                let [a, b] = m.split(p, k);
                let undecided = |v| m.outcome(v).unwrap().iter().filter(|x| x.is_none()).count();
                (
                    undecided(a) + undecided(b),
                    a.count_ones().max(b.count_ones()),
                    k,
                )
            });
        let Some(k) = next else { break };
        available &= !(1 << k);
        p = m.observe(p, k, Some(read(k)));
        assert_ne!(p, 0);
    }
    p
}

#[test]
fn indistinguishable_worlds_must_stay_open() {
    let m = Model {
        yes: [1, 3, 3, 3, 3, 3],
        pass: [1, 3],
    };
    let p = m.observe(3, 0, None);
    assert_eq!(p, 3);
    let left = recover(&m, p, ALL ^ 1, |_| panic!("no informative fallback"));
    assert_eq!(m.outcome(left), Some([None, Some(true)]));
    let leaked = m.observe(p, 0, Some(false));
    assert_eq!(m.outcome(leaked), Some([Some(false), Some(true)]));
    assert_ne!(m.outcome(leaked), m.outcome(left));
}

#[test]
fn absent_comparison_never_filters_either_terminal() {
    let m = Model {
        yes: [3, 5, 0, 0, 0, 0],
        pass: [3, 5],
    };
    for k in 0..6 {
        assert_eq!(m.observe(15, k, None), 15);
    }
    assert_eq!(recover(&m, 15, 0, |_| unreachable!()), 15);
    assert_eq!(m.outcome(15), Some([None, None]));
    assert_eq!(m.outcome(0), None);
}

#[derive(Default)]
pub(super) struct Stats {
    first: [[usize; 4]; 2],
    all: [[usize; 4]; 2],
    improved: [usize; 2],
    calls: [usize; 2],
}

impl Stats {
    pub(super) fn check(
        &mut self,
        m: &Model,
        cases: &[(usize, u8)],
        p: Pool,
        k: usize,
        used: usize,
        sig: usize,
    ) {
        assert_eq!(m.observe(p, k, None), p);
        let prior = classify(m, p);
        let mut last = None;
        for (mode, blocked) in [1 << k, 3 << (2 * (k / 2))].into_iter().enumerate() {
            let available = ALL & !used & !blocked;
            let mut asked = 0usize;
            let final_pool = recover(m, p, available, |q| {
                assert!(q != k && (available & (1 << q)) != 0 && (asked & (1 << q)) == 0);
                asked |= 1 << q;
                sig & (1 << q) != 0
            });
            // Independent oracle: original rows indistinguishable on every
            // previously known or still observable comparison. The unavailable
            // direction is not used, even for a history known by the test.
            let known = (used & !(1 << k)) | available;
            let mut reference = 0u128;
            let mut out = [0u8; 2];
            for (index, &(candidate, result)) in cases.iter().enumerate() {
                if (candidate ^ sig) & known == 0 {
                    reference |= 1u128 << index;
                    for (i, value) in out.iter_mut().enumerate() {
                        *value |= 1 << ((result >> i) & 1);
                    }
                }
            }
            let oracle = out.map(|v| match v {
                1 => Some(false),
                2 => Some(true),
                3 => None,
                _ => unreachable!(),
            });
            assert_eq!(m.outcome(final_pool), Some(oracle));
            assert_eq!(reference & !final_pool, 0);
            assert_eq!(final_pool & !p, 0);
            if let Some(first) = last {
                assert_eq!(first & !reference, 0);
            }
            last = Some(reference);
            let status = classify(m, final_pool);
            self.all[mode][status] += 1;
            if prior != status {
                self.improved[mode] += 1;
            }
            if used.count_ones() == 1 {
                self.first[mode][status] += 1;
            }
            self.calls[mode] += asked.count_ones() as usize;
        }
    }
    pub(super) fn report(&self, key: (usize, usize), first: usize, n: usize, cost: u32) {
        for mode in 0..2 {
            let [a, b, c, d] = self.first[mode];
            let [e, f, g, h] = self.all[mode];
            assert_eq!(a + b + c + d, n);
            assert_eq!(e + f + g + h, cost as usize);
            println!(
                "FALL51,{},{},{},{mode},{n},{a},{b},{c},{d},{cost},{e},{f},{g},{h},{},{}",
                key.0, key.1, KEYS[first], self.improved[mode], self.calls[mode]
            );
        }
    }
}

#[path = "multiple_loss.rs"]
pub(super) mod multiple_loss;
