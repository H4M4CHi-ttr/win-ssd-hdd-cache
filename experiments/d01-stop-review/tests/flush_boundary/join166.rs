//! Parent 91, origin [1,2). Retry budget excludes initial issue.
//! Terminal consumption and conditional publication are one serialized step.
use super::*;
#[derive(Clone, Copy)]
struct Child {
    id: usize,
    revision: u64,
    byte: u8,
}
struct Parent {
    remaining: usize,
    issued: usize,
    live: Option<Child>,
    retryable: bool,
    published: Vec<u8>,
}
impl Parent {
    fn issue(&mut self, proof: Proof, revision: u64, byte: u8) -> Option<Child> {
        if self.live.is_some() || !self.published.is_empty() || !proof.allows() {
            return None;
        }
        if self.issued > 0 {
            if !self.retryable || self.remaining == 0 {
                return None;
            }
            self.remaining -= 1;
        }
        self.retryable = false;
        self.issued += 1;
        let child = Child {
            id: self.issued,
            revision,
            byte,
        };
        self.live = Some(child);
        Some(child)
    }
    fn finish(&mut self, id: usize, current: Option<u64>, proof: Proof) {
        let Some(c) = self.live else { return };
        if c.id != id {
            return;
        }
        self.live = None;
        if !proof.allows() {
            return;
        }
        let Some(revision) = current else { return };
        if revision > c.revision {
            self.retryable = true;
        } else if revision == c.revision && self.published.is_empty() {
            self.published.push(c.byte);
        }
    }
}
fn fresh() -> Proof {
    Proof {
        binding: Some(EXPECTED),
        writes: Some(vec![]),
        stable_until_return: true,
        ordered: true,
    }
}
#[test]
fn finite_retry_of_discarded_origin_read() {
    // W overlapping write retired before return, R stable, M unknown revision,
    // B overlap still active at reissue, P child outstanding, L missing binding.
    for (budget, events, count, expected) in [
        (0, "WR", 1, None),
        (1, "WR", 2, Some(66)),
        (1, "WWR", 2, None),
        (2, "WWR", 3, Some(67)),
        (2, "WWWR", 3, None),
        (2, "WR", 2, Some(66)),
        (2, "WMR", 2, None),
        (2, "WB", 1, None),
        (2, "WP", 2, None),
        (2, "WLR", 2, None),
    ] {
        let mut p = Parent {
            remaining: budget,
            issued: 0,
            live: None,
            retryable: false,
            published: vec![],
        };
        let (mut rev, mut byte) = (17, 65);
        for event in events.chars() {
            let mut start = fresh();
            if event == 'B' {
                start.writes = Some(std::iter::once(1..2).collect::<Vec<_>>());
            }
            let Some(c) = p.issue(start, rev, byte) else {
                break;
            };
            for prior in 1..c.id {
                p.finish(prior, Some(rev), fresh());
            }
            assert_eq!(p.live.unwrap().id, c.id);
            assert!(p.published.is_empty());
            if event == 'P' {
                break;
            }
            if event == 'W' {
                rev += 1;
                byte += 1;
            }
            let mut end = fresh();
            if event == 'L' {
                end.binding = None;
            }
            p.finish(c.id, (event != 'M').then_some(rev), end);
            p.finish(c.id, Some(rev), fresh());
            if event != 'R' {
                assert!(p.published.is_empty());
            }
        }
        for id in 1..=p.issued {
            if p.live.map(|c| c.id) != Some(id) {
                p.finish(id, Some(rev), fresh());
            }
        }
        if !events.ends_with('B') {
            assert!(p.issue(fresh(), rev, byte).is_none());
        }
        assert_eq!(p.issued, count);
        assert_eq!(p.remaining + count, 1 + budget);
        assert_eq!(p.published.as_slice(), expected.as_slice());
        assert_eq!(p.live.is_some(), events.ends_with('P'));
        println!(
            "JON166,{budget},{events},{count},{},{},{}",
            p.published.len(),
            p.published.first().copied().unwrap_or(0),
            p.live.is_some()
        );
    }
}

#[path = "join167.rs"]
mod join167;
