//! Logical sizes only. Reserve before acceptance, including active children
//! that could all detach. One serialized step per method, unique parent IDs.
use super::*;
use std::collections::BTreeMap;
#[derive(Default)]
struct Pool168(BTreeMap<usize, (u64, Work)>);
impl Pool168 {
    fn usage(&self) -> (usize, u64) {
        (self.0.len(), self.0.values().map(|(n, _)| *n).sum())
    }
    fn admit(&mut self, id: usize, n: u64) -> bool {
        let (count, used) = self.usage();
        if self.0.contains_key(&id) || count >= 3 || n == 0 || n > 12 - used {
            return false;
        }
        let mut p = Parent {
            remaining: 0,
            issued: 0,
            live: None,
            retryable: false,
            published: vec![],
        };
        p.issue(fresh(), 17, 65).unwrap();
        self.0.insert(
            id,
            (
                n,
                Work {
                    parent: Some(p),
                    retained: None,
                    expired: false,
                    results: vec![],
                    releases: 0,
                },
            ),
        );
        true
    }
    fn expire(&mut self) {
        for (_, work) in self.0.values_mut() {
            work.expired = true;
            work.resolve(Ownership::Private);
            assert!(work.retained.is_some());
            assert_eq!(work.releases, 0);
            assert_eq!(work.results, [Outcome167::Failed]);
        }
    }
    fn finish(&mut self, id: usize, child: usize) -> bool {
        let Some((_, work)) = self.0.get_mut(&id) else {
            return false;
        };
        work.terminal(child, 17, Ownership::Private);
        if work.releases == 0 {
            return false;
        }
        assert_eq!(work.results, [Outcome167::Failed]);
        self.0.remove(&id);
        true
    }
}

#[test]
fn detached_reservations_survive_expiry() {
    for (name, sizes, request, after) in [
        ("count", &[1u64, 1, 1][..], 1, true),
        ("bytes", &[8, 4], 1, true),
        ("cross_bytes", &[3, 7], 4, true),
        ("both", &[2, 5, 5], 1, true),
        ("still_too_large", &[1, 10], 3, false),
        ("overflow", &[1], u64::MAX, false),
    ] {
        let mut pool = Pool168::default();
        for (id, n) in sizes.iter().enumerate() {
            assert!(pool.admit(id, *n));
        }
        let before = (sizes.len(), sizes.iter().sum::<u64>());
        assert_eq!(pool.usage(), before);
        assert!(!pool.admit(9, request));
        for _ in 0..4 {
            pool.expire();
            assert!(!pool.finish(0, 2));
            assert!(!pool.admit(9, request));
            assert_eq!(pool.usage(), before);
            for (id, n) in sizes.iter().enumerate() {
                assert_eq!(pool.0[&id].0, *n);
                assert_eq!(pool.0[&id].1.retained.unwrap().id, 1);
            }
        }
        assert!(pool.finish(0, 1));
        assert!(!pool.finish(0, 1));
        assert_eq!(pool.usage(), (before.0 - 1, before.1 - sizes[0]));
        assert_eq!(pool.admit(9, request), after);
        pool.expire();
        let (count, bytes) = pool.usage();
        assert!(count <= 3 && bytes <= 12);
        assert_eq!(count, before.0 - 1 + usize::from(after));
        assert_eq!(bytes, before.1 - sizes[0] + if after { request } else { 0 });
        println!(
            "JON168,{name},{},{},{request},{after},{count},{bytes}",
            before.0, before.1
        );
    }
}

#[path = "join169.rs"]
mod join169;
