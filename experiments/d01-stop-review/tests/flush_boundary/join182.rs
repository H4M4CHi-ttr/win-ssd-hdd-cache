//! Receiver.accept now records intent only. Parent effect and local confirmation
//! are distinct. Only the simulated sink sees actual application history.
//! Exclusive successor and no outstanding invocation are required for a
//! definitive negative. A missing positive receipt is NOT such a negative.
use super::*;
#[derive(Default)]
struct Sink(Vec<Completion>);
enum Evidence {
    Applied(Completion),
    FencedAbsent(Completion),
    Unknown,
}
impl Sink {
    // The sink's single assignment is itself the effect; local ack can be lost.
    fn apply_once(&mut self, msg: Completion) -> Completion {
        if self.0.is_empty() {
            self.0.push(msg);
        }
        self.0[0]
    }
    fn inspect(&self, mode: &str, msg: Completion) -> Evidence {
        match mode {
            "authoritative" | "positive_only" => match self.0.first() {
                Some(&done) => Evidence::Applied(done),
                None if mode == "authoritative" => Evidence::FencedAbsent(msg),
                None => Evidence::Unknown,
            },
            "stale" => Evidence::Applied(Completion {
                generation: msg.generation - 1,
                ..msg
            }),
            _ => Evidence::Unknown,
        }
    }
}
fn resume(mode: &str, intent: Completion, sink: &mut Sink) -> Option<Completion> {
    match mode {
        "atomic" => Some(sink.apply_once(intent)),
        "blind_retry" => {
            sink.0.push(intent);
            Some(intent)
        } // fault control
        _ => match sink.inspect(mode, intent) {
            Evidence::Applied(m) if m == intent => Some(m),
            Evidence::FencedAbsent(m) if m == intent => {
                sink.0.push(intent);
                Some(intent)
            }
            _ => None,
        },
    }
}

#[test]
fn separate_intent_from_parent_effect() {
    for result in [Outcome167::Data(66), Outcome167::Failed] {
        let msg = Completion {
            parent: 91,
            generation: 8,
            result,
        };
        for mode in [
            "atomic",
            "authoritative",
            "positive_only",
            "unobservable",
            "stale",
            "blind_retry",
        ] {
            let mut paired = None;
            for prior in [false, true] {
                let mut receiver = Receiver {
                    authorized: msg,
                    accepted: None,
                };
                assert!(receiver.accept(msg));
                let mut sink = Sink::default();
                if prior {
                    if mode == "atomic" {
                        sink.apply_once(msg);
                    } else {
                        sink.0.push(msg);
                    }
                }
                // Worker stops before local confirmation in both histories.
                let mut confirmed = None;
                let visible = (receiver.accepted, confirmed);
                if let Some(other) = paired {
                    assert_eq!(visible, other);
                }
                paired = Some(visible);
                let t = Ticket170 {
                    id: 1,
                    generation: 8,
                    bytes: 4,
                    right: AtomicU8::new(TERMINATED171),
                };
                let mut owner = Owner170 {
                    slots: Slots {
                        pool: Pool168::default(),
                        pending: None,
                    },
                    live: &t,
                };
                assert!(owner.slots.pool.admit(10, 3) && owner.slots.pool.admit(11, 5));
                owner.slots.pool.expire();
                assert!(owner.slots.reserve(1, 4));
                let mut refunds = 0;
                for _ in 0..2 {
                    assert!(!receiver.accept(msg));
                    if confirmed.is_none() {
                        confirmed = resume(mode, receiver.accepted.unwrap(), &mut sink);
                    }
                    if reconcile(Delivery180::Unknown, confirmed, msg) == Delivery180::Done {
                        refunds += usize::from(settle(&mut owner, (1, 8)));
                    }
                }
                let expected = match mode {
                    "atomic" | "authoritative" => 1,
                    "blind_retry" => 1 + usize::from(prior),
                    _ => usize::from(prior),
                };
                assert_eq!(sink.0, vec![msg; expected]);
                let verified = matches!(mode, "atomic" | "authoritative" | "blind_retry")
                    || (mode == "positive_only" && prior);
                assert_eq!(refunds, usize::from(verified));
                assert_eq!(owner.slots.usage(), if verified { (2, 8) } else { (3, 12) });
                println!(
                    "JON182,{result:?},{mode},{prior},{},{refunds}",
                    sink.0.len()
                );
            }
        }
    }
}

#[path = "join183.rs"]
mod join183;

#[path = "join184.rs"]
mod join184;

#[path = "join185.rs"]
mod join185;
