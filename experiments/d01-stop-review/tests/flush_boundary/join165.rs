//! Only the origin READ [1,2), already admitted. P=preliminary check,
//! W=overlap admitted, T=overlap retired, D=disjoint, R=atomic return.
//! Lower READ result stays private until R.
use super::*;
struct Observation {
    cut: u64,
    read_id: u64,
    scope: Option<std::ops::Range<usize>>,
    revision: Option<u64>,
    proof: Proof,
}
impl Observation {
    fn permits(self, now: u64) -> bool {
        self.cut == now
            && self.read_id == 91
            && self.scope == Some(1..2)
            && self.revision == Some(17)
            && self.proof.allows()
    }
}
#[test]
fn revalidate_origin_read_at_return() {
    for (events, expected) in [
        ("PR", "returned"),
        ("PRW", "returned"),
        ("PDR", "returned"),
        ("WPR", "conflict"),
        ("PWR", "conflict"),
        ("PWTR", "changed"),
        ("PBR", "missing"),
        ("PSR", "missing"),
        ("PGR", "missing"),
        ("PLR", "missing"),
        ("POR", "missing"),
        ("PAR", "stale"),
        ("PIR", "foreign"),
    ] {
        let mut revision = 17;
        let mut writes = Vec::new();
        let mut fault = None;
        let mut pre = None;
        let mut outcome = None;
        for (n, event) in events.chars().enumerate() {
            let now = n as u64 + 1;
            match event {
                'W' => {
                    writes.push(1..2);
                    revision += 1;
                }
                'D' => writes.push(0..1),
                'T' => {
                    assert_eq!(writes.pop(), Some(1..2));
                }
                'P' | 'R' => {
                    // Fresh evidence, not a copy of the admission or preliminary permit.
                    let obs = Observation {
                        cut: if fault == Some('A') { 1 } else { now },
                        read_id: if fault == Some('I') { 92 } else { 91 },
                        scope: (fault != Some('S')).then_some(1..2),
                        revision: (fault != Some('G')).then_some(revision),
                        proof: Proof {
                            binding: (fault != Some('B')).then_some(EXPECTED),
                            writes: (fault != Some('L')).then(|| writes.clone()),
                            stable_until_return: true,
                            ordered: fault != Some('O'),
                        },
                    };
                    let ok = obs.permits(now);
                    if event == 'P' {
                        pre = Some(ok);
                    } else {
                        assert!(outcome.replace(ok).is_none());
                    }
                }
                'B' | 'S' | 'G' | 'L' | 'O' | 'A' | 'I' => fault = Some(event),
                _ => unreachable!(),
            }
        }
        let returned = outcome.unwrap();
        assert_eq!(returned, expected == "returned");
        assert_eq!(pre.unwrap(), events != "WPR");
        println!("JON165,{events},{expected},{},{returned}", pre.unwrap());
    }
}
