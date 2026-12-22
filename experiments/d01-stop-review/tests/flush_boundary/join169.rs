//! Two contenders, each observes, reserves, then commits or fails before issue.
//! One indivisible transition per call. The two retained children never terminate.
use super::*;
struct Slots {
    pool: Pool168,
    pending: Option<(usize, u64)>,
}
impl Slots {
    fn usage(&self) -> (usize, u64) {
        let (n, b) = self.pool.usage();
        (
            n + usize::from(self.pending.is_some()),
            b + self.pending.map_or(0, |p| p.1),
        )
    }
    fn reserve(&mut self, id: usize, size: u64) -> bool {
        let (n, b) = self.usage();
        if n >= 3 || size == 0 || size > 12 - b || self.pool.0.contains_key(&id) {
            return false;
        }
        self.pending = Some((id, size));
        true
    }
    fn finish(&mut self, id: usize, fail: bool) -> bool {
        let Some((owner, size)) = self.pending else {
            return false;
        };
        if id != owner {
            return false;
        }
        self.pending = None;
        !fail && self.pool.admit(id, size)
    }
}

#[test]
fn compete_for_final_count_and_bytes() {
    for mask in 0u8..64 {
        if mask.count_ones() != 3 {
            continue;
        }
        for failure in 0..4 {
            let mut s = Slots {
                pool: Pool168::default(),
                pending: None,
            };
            assert!(s.pool.admit(10, 3) && s.pool.admit(11, 5));
            s.pool.expire();
            let sizes = [4u64, 3];
            let mut step = [0; 2];
            let mut won = [false; 2];
            let mut accepted = [false; 2];
            let mut failed = 0;
            // Fault control: A takes count first, B takes bytes first.
            // A failed second acquisition leaves the first charge behind.
            let mut count = None;
            let mut bytes = None;
            let mut partial = false;
            let mut split_accepted = None;
            let mut stale = [false; 2];
            for t in 0..6 {
                let i = usize::from((mask >> t) & 1);
                let fail = failure & (1 << i) != 0;
                match step[i] {
                    0 => stale[i] = s.usage() == (2, 8),
                    1 => {
                        let before = s.usage();
                        won[i] = s.reserve(i, sizes[i]);
                        assert_eq!(won[i], before == (2, 8));
                        assert_eq!(s.usage(), if won[i] { (3, 8 + sizes[i]) } else { before });
                        let first = if i == 0 { &mut count } else { &mut bytes };
                        if first.is_none() {
                            *first = Some(i);
                        }
                    }
                    2 => {
                        let before = s.usage();
                        accepted[i] = s.finish(i, fail);
                        assert_eq!(accepted[i], won[i] && !fail);
                        if won[i] && fail {
                            failed += 1;
                            assert_eq!(s.usage(), (2, 8));
                        } else {
                            assert_eq!(s.usage(), before);
                        }
                        if (if i == 0 { count } else { bytes }) == Some(i) {
                            let second = if i == 0 { &mut bytes } else { &mut count };
                            if second.is_none() {
                                *second = Some(i);
                                if fail {
                                    count = None;
                                    bytes = None;
                                } else {
                                    split_accepted = Some(i);
                                }
                            }
                        }
                    }
                    _ => unreachable!(),
                }
                partial |= count != bytes;
                step[i] += 1;
                let (n, b) = s.usage();
                assert!(n <= 3 && b <= 12);
                for id in [10, 11] {
                    assert!(s.pool.0[&id].1.retained.is_some());
                }
            }
            assert!(s.pending.is_none());
            let winners = accepted.iter().filter(|&&v| v).count();
            assert!(winners <= 1);
            assert_eq!(s.pool.usage().0, 2 + winners);
            let probe = s.reserve(9, 4);
            assert_eq!(probe, winners == 0);
            if probe {
                assert!(s.finish(9, false));
            }
            assert_eq!(s.pool.usage().0, 3);
            let leaked = split_accepted.is_none() && (count.is_some() || bytes.is_some());
            assert!(partial);
            println!(
                "JON169,{mask:06b},{failure},{winners},{failed},{probe},{leaked},{}",
                stale == [true, true] && failure == 0
            );
        }
    }
}

#[path = "join170.rs"]
mod join170;
