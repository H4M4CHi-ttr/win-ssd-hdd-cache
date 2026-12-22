//! A spent retry budget does not itself fail the last live attempt.
//! Expiry closes publication. Private means child-owned storage, lifetime,
//! and completion context with no reference back to parent-owned resources.
use super::*;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ownership {
    Private,
    Borrowed,
    Unknown,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Outcome167 {
    Failed,
    Data(u8),
}
struct Work {
    parent: Option<Parent>,
    retained: Option<Child>,
    expired: bool,
    results: Vec<Outcome167>,
    releases: usize,
}
impl Work {
    fn resolve(&mut self, ownership: Ownership) {
        let Some(p) = self.parent.as_mut() else {
            return;
        };
        if self.expired
            && ownership == Ownership::Private
            && let Some(c) = p.live.take()
        {
            self.retained = Some(c);
        }
        if p.live.is_some() {
            return;
        }
        let result = match p.published.first() {
            Some(&x) => Outcome167::Data(x),
            None => Outcome167::Failed,
        };
        self.parent = None;
        self.results.push(result);
    }
    fn terminal(&mut self, id: usize, rev: u64, ownership: Ownership) {
        if self.retained.is_some_and(|c| c.id == id) {
            self.retained = None;
            self.releases += 1;
            return;
        }
        let Some(p) = self.parent.as_mut() else {
            return;
        };
        if !p.live.is_some_and(|c| c.id == id) {
            return;
        }
        p.finish(id, (!self.expired).then_some(rev), fresh());
        self.releases += 1;
        self.resolve(ownership);
    }
}
fn violations(results: &[Outcome167], held: bool, terminal: bool, allowed: bool) -> [bool; 3] {
    [
        results.len() > 1,
        !terminal && !held,
        !allowed && results.iter().any(|o| matches!(o, Outcome167::Data(_))),
    ]
}
#[test]
fn exhausted_parent_and_isolated_child() {
    use Outcome167::*;
    for owner in [Ownership::Private, Ownership::Borrowed, Ownership::Unknown] {
        // X expiry, T current terminal, W conflicted terminal, O stale notification.
        for events in ["XXOTT", "XXO", "WXT", "TXO"] {
            let mut p = Parent {
                remaining: 1,
                issued: 0,
                live: None,
                retryable: false,
                published: vec![],
            };
            let old = p.issue(fresh(), 17, 65).unwrap();
            p.finish(old.id, Some(18), fresh());
            let last = p.issue(fresh(), 18, 66).unwrap();
            assert_eq!((p.remaining, p.issued), (0, 2));
            let mut work = Work {
                parent: Some(p),
                retained: None,
                expired: false,
                results: vec![],
                releases: 0,
            };
            work.resolve(owner);
            assert!(work.results.is_empty());
            let mut terminal = false;
            let mut early_failure = false;
            for event in events.chars() {
                match event {
                    'X' => {
                        work.expired = true;
                        work.resolve(owner);
                    }
                    'O' => work.terminal(old.id, 18, owner),
                    'W' | 'T' => {
                        terminal = true;
                        work.terminal(last.id, if event == 'W' { 19 } else { 18 }, owner);
                    }
                    _ => unreachable!(),
                }
                let live = work.parent.as_ref().and_then(|p| p.live);
                let held = live.is_some() || work.retained.is_some();
                assert_eq!(
                    usize::from(live.is_some()) + usize::from(work.retained.is_some()),
                    usize::from(!terminal)
                );
                assert_eq!(work.releases, usize::from(terminal));
                assert_eq!(
                    violations(&work.results, held, terminal, events == "TXO"),
                    [false; 3]
                );
                if !terminal {
                    assert_eq!(work.retained.is_some(), owner == Ownership::Private);
                    early_failure |= work.results == [Failed];
                }
                if events == "TXO" {
                    assert_eq!(work.results, [Data(66)]);
                } else if terminal || owner == Ownership::Private {
                    assert_eq!(work.results, [Failed]);
                } else {
                    assert!(work.results.is_empty());
                }
            }
            println!(
                "JON167,{owner:?},{events},{early_failure},{},{},{}",
                work.results.len(),
                work.releases,
                work.retained.is_some()
            );
        }
    }
    assert_eq!(
        violations(&[Failed, Failed], false, true, false),
        [true, false, false]
    );
    assert_eq!(
        violations(&[Failed], false, false, false),
        [false, true, false]
    );
    assert_eq!(
        violations(&[Data(66)], true, false, false),
        [false, false, true]
    );
}

#[path = "join168.rs"]
mod join168;
