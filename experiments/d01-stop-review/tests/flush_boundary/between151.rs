//! Synthetic range samples. One target-wide revision per logical WRITE,
//! even when the stored value is unchanged. Other recovery gates held good.
use super::*;

struct Model {
    origin: Origin,
    bytes: [u8; 2],
}
impl Model {
    fn sample(&self, pos: usize) -> (Origin, usize, u8) {
        (self.origin, pos, self.bytes[pos])
    }
    fn logical_write(&mut self, pos: usize, value: u8) {
        self.origin.generation += 1;
        self.bytes[pos] = value;
    }
}

#[test]
fn split_evidence_across_logical_write() {
    for first in 0..2 {
        for dest in 0..2 {
            for same in [false, true] {
                for phase in ["before", "between", "after", "resample"] {
                    let target = *b"BC";
                    let mut m = Model {
                        origin: STALE,
                        bytes: target,
                    };
                    if !same {
                        m.bytes[dest] = b'A';
                    }
                    let mut samples = Vec::new();
                    if phase == "before" {
                        m.logical_write(dest, target[dest]);
                    }
                    samples.push(m.sample(first));
                    if matches!(phase, "between" | "resample") {
                        m.logical_write(dest, target[dest]);
                    }
                    samples.push(m.sample(1 - first));
                    if phase == "after" {
                        m.logical_write(dest, target[dest]);
                    }
                    assert_eq!(m.origin, EXPECTED);
                    assert_eq!(m.bytes, target);
                    let valid = |s: &[(Origin, usize, u8)]| {
                        let spans = s.iter().map(|&(o, p, _)| (o, p, 1)).collect::<Vec<_>>();
                        covers(&spans) && s.iter().all(|&(o, _, _)| o == m.origin)
                    };
                    let original = valid(&samples);
                    assert_eq!(original, phase == "before");
                    let value_only = samples.iter().all(|&(_, p, v)| m.bytes[p] == v);
                    assert_eq!(
                        value_only,
                        same || phase == "before" || (phase != "after" && first != dest)
                    );
                    if phase == "resample" {
                        assert!(!original);
                        samples = vec![m.sample(first), m.sample(1 - first)];
                    }
                    let r = through_check(
                        true,
                        true,
                        false,
                        Some(EXPECTED),
                        Sync::Verified,
                        Some(m.origin),
                        |log| {
                            if valid(&samples) {
                                commit_cold(log, Sync::Verified)
                            } else {
                                Trial38 {
                                    log,
                                    sync: Sync::Verified,
                                    result: Err(Stop::Blocked),
                                }
                            }
                        },
                    );
                    let ok = r.result.is_ok();
                    assert_eq!(ok, matches!(phase, "before" | "resample"));
                    assert_eq!(
                        r.log.iter().filter(|x| **x == resume()).count(),
                        usize::from(ok)
                    );
                    if ok {
                        assert_cold_refill150(r.log);
                    }
                    println!("MID151,{first},{dest},{same},{phase},{original},{value_only},{ok}");
                }
            }
        }
    }
}
