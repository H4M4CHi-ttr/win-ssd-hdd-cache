//! Identity classification only. An unrelated new request still needs
//! every independent authorization before any real or simulated effect.
use super::*;

#[derive(Clone, Copy)]
struct Submission {
    actor: Authority,
    original: Option<Ticket>,
}
#[derive(Clone, Copy)]
struct Birth {
    original: Ticket,
    issuer_serial: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Classification {
    Held,
    Unknown,
    New,
    Duplicate,
}

struct Ledger {
    old: Ticket,
    snapshot: Image,
    // Synthetic authoritative admission record, separate from both
    // recovered fields. Absence of an entry is not proof of novelty.
    birth: Option<Birth>,
    used: Option<Ticket>,
}
impl Ledger {
    fn submit(&mut self, s: Submission) -> Classification {
        use Classification::*;
        let Some(key) = s.original else {
            return Unknown;
        };
        if key == self.old {
            assert_eq!(local_recovery(key, self.snapshot), State::Hold);
            return Held;
        }
        if key != s.actor.grant.request {
            return Unknown;
        }
        if self.used == Some(key) {
            return Duplicate;
        }
        let Some(record) = self.birth else {
            return Unknown;
        };
        if record.original != key || record.issuer_serial != 2 {
            return Unknown;
        }
        self.used = Some(key);
        New
    }
}
pub(super) fn check(old: Ticket, img: Image, worker: u8, order: usize, stage: &str, prior: &str) {
    use Classification::*;
    assert_eq!(local_recovery(old, img), State::Hold);
    let actor = Authority {
        grant: Grant {
            request: old,
            worker,
            slot: MAX,
        },
        generation: 7,
    };
    let mut successor = actor;
    advance(&mut successor);
    successor.grant.worker = 1 - worker;
    let unrelated = Ticket {
        request: old.request + 1,
        ..old
    };
    let mut fresh = successor;
    fresh.grant.request = unrelated;
    let retry = Submission {
        actor: successor,
        original: Some(old),
    };
    let new = Submission {
        actor: fresh,
        original: Some(unrelated),
    };
    let proof = Birth {
        original: unrelated,
        issuer_serial: 2,
    };
    // An actor-scoped key splits one logical operation into two.
    ledgers133::compare_lists(old, img, retry, new, proof, order, prior, stage);
    let mut naive = BTreeSet::new();
    assert!(naive.insert((old.request, actor.generation)));
    assert!(naive.insert((old.request, successor.generation)));
    for fresh_first in [false, true] {
        let mut book = Ledger {
            old,
            snapshot: img,
            birth: Some(proof),
            used: None,
        };
        if fresh_first {
            assert_eq!(book.submit(new), New);
        }
        assert_eq!(book.submit(retry), Held);
        // A new envelope number does not erase the original identity.
        assert_eq!(
            book.submit(Submission {
                actor: fresh,
                ..retry
            }),
            Held
        );
        assert_eq!(
            book.submit(Submission {
                actor: fresh,
                original: None
            }),
            Unknown
        );
        assert_eq!(
            book.submit(Submission {
                actor: successor,
                ..new
            }),
            Unknown
        );
        if !fresh_first {
            assert_eq!(book.submit(new), New);
        }
        let mut third = fresh;
        advance(&mut third);
        assert_eq!(
            book.submit(Submission {
                actor: third,
                ..new
            }),
            Duplicate
        );
        assert_eq!(book.submit(retry), Held);
        assert!(book.used == Some(unrelated) && view(book.snapshot) == view(img));
        for invalid in [
            None,
            Some(Birth {
                original: old,
                ..proof
            }),
            Some(Birth {
                issuer_serial: 1,
                ..proof
            }),
        ] {
            let mut unproven = Ledger {
                old,
                snapshot: img,
                birth: invalid,
                used: None,
            };
            assert_eq!(unproven.submit(new), Unknown);
            assert!(unproven.used.is_none());
        }
    }
    // The two recovered records cannot refute a common rollback.
    if stage == "rollback_both" {
        assert!(view(img) == view(initial(old)));
        assert_eq!(restart(old, img), State::Fresh);
    }
    println!("ID132,{order},{prior},{stage},Held,Held,Unknown,New,Duplicate");
}

#[test]
fn earlier_unobserved_stops_stay_unresolved() {
    let mut seen = BTreeSet::new();
    for line in include_str!("../../fixtures/shared128.csv").lines().skip(1) {
        let f: Vec<_> = line.split(',').collect();
        if f[0] == "3" {
            assert_eq!(&f[5..], ["true", "1"]);
            assert!(seen.insert(f[1..5].join(",")));
        }
    }
    assert_eq!(seen.len(), 24);
}

#[path = "ledgers133.rs"]
mod ledgers133;
