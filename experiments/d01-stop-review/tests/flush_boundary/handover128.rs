//! A submission carries no executable permit. Only the serialized shared
//! transition can consume the request and emit the first simulated effect.
use super::*;

struct Shared128 {
    original: Authority,
    current: Authority,
    slot: FinalSlot,
    queued: Option<Authority>,
    now: u8,
    receipts: bool,
    log: Vec<String>,
}
impl Shared128 {
    fn submit(&mut self, who: Authority) {
        if self.now < DEADLINE
            && self.queued.is_none()
            && !self.slot.request.gate.dispatched
            && self.slot.active == Some(who.grant)
            && who == self.original
            && who == self.current
        {
            self.queued = Some(who);
        }
    }
    // Only the shared controller can move this request into transport.
    fn consume(&mut self) -> Option<Authority> {
        let who = self.queued.take()?;
        if self.now >= DEADLINE || who != self.original || who != self.current {
            return None;
        }
        self.slot.apply(who.grant, self.receipts).then_some(who)
    }
    fn dispatch(&mut self) {
        if self.consume().is_some() {
            mutate(&mut self.log);
        }
    }
    fn effects(&self) -> usize {
        self.log
            .iter()
            .filter(|s| **s == write(40, 0, "4445", false))
            .count()
    }
}

#[test]
fn only_shared_side_dispatches_once() {
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut base = trial.log;
    for t in ids {
        base.push(read(t.request, 0, 2));
    }
    for t in ids {
        fallback(&mut base, t.request, t.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &base));
    let mut pair = ids.map(|owner| Fence {
        expected: Receipt107 {
            owner,
            result: done.caller_result(owner.request).unwrap().clone(),
        },
        returned: false,
        retired: false,
        stop: None,
    });
    for j in 0..2 {
        let ack = pair[j].expected.clone();
        assert!(pair[j].receive(&ack));
        base.push(control("retire_request", ids[j].request));
        let r = run_trace(&crate::trace("4141", &base));
        assert!(pair[j].retire(ids[j], &base, &r, base.len() - 1));
    }
    let receipts = ready(&pair, &run_trace(&crate::trace("4141", &base)));
    assert!(receipts);
    let mut totals = [[0usize; 3]; 8];
    let mut seen = BTreeSet::new();
    let mut normal = BTreeSet::new();
    let mut silent = vec![];
    for line in include_str!("../../fixtures/generation127.csv")
        .lines()
        .skip(1)
    {
        let f: Vec<_> = line.split(',').collect();
        if f[5] != "at_A_and_M" {
            continue;
        }
        let sealed = f[0] == "true";
        let worker = f[1].parse::<u8>().unwrap();
        let yielded = f[2] == "true";
        let stage = f[3].parse::<usize>().unwrap();
        let raw = f[4];
        assert!(seen.insert((sealed, worker, yielded, stage, raw)));
        let mut paths = vec![(stage, raw.to_owned())];
        if stage == 3 {
            // Detect between submission and dispatch, expire there, or
            // withhold a return receipt. Preserve the source case unchanged.
            paths.extend([
                (5, raw.replace('D', "").replace("AM", "ADM")),
                (6, raw.replace('X', "").replace("AM", "AXM")),
                (7, raw.to_owned()),
            ]);
        }
        for (mode, path) in paths {
            let (mut store, last) = prepare120(ids, yielded);
            let mut request = Request {
                budget: Budget {
                    baseline: store.revision,
                    used: 0,
                    finished: false,
                    expired: false,
                },
                gate: ready_barrier(),
            };
            for _ in 1..MAX {
                assert!(!request.budget.tick(&mut store, |_| {}, false));
            }
            assert!(store.install(store.prepare(Update::Publish(last))));
            let mut slot = FinalSlot {
                request,
                active: None,
                sampled: false,
            };
            let grant = slot.reserve(worker).unwrap();
            let who = Authority {
                grant,
                generation: 7,
            };
            let mut image = slot.sample(grant, &store);
            if sealed {
                assert!(slot.finish(grant, &mut store, image.take()));
            }
            let mut shared = Shared128 {
                original: who,
                current: who,
                slot,
                queued: None,
                now: DEADLINE - 1,
                receipts: receipts && mode != 7,
                log: base.clone(),
            };
            let mut submitted = false;
            for event in path.chars() {
                match event {
                    'S' | 'N' | 'a' | 'c' => {}
                    'R' => assert!(shared.slot.reserve(1 - worker).is_none()),
                    'C' => assert!(shared.slot.finish(grant, &mut store, image.take())),
                    'D' => assert!(shared.slot.revoke(grant)),
                    'X' => shared.now = DEADLINE,
                    'G' => advance(&mut shared.current),
                    'A' => {
                        shared.submit(Authority {
                            generation: 6,
                            ..who
                        });
                        assert!(shared.queued.is_none());
                        shared.submit(who);
                        shared.submit(who);
                        submitted = shared.queued.is_some();
                        assert_eq!(shared.effects(), 0);
                        assert!(!shared.slot.request.gate.dispatched);
                    }
                    'M' => {
                        // No oracle event or hidden stop status enters dispatch.
                        let view = (
                            worker,
                            yielded,
                            sealed,
                            shared.now,
                            shared.current.generation,
                            shared.queued == Some(who),
                            shared.slot.active == Some(grant),
                            shared.slot.request.budget.used,
                            shared.slot.request.budget.finished,
                            shared.slot.request.gate.dispatched,
                            shared.receipts,
                            store.revision,
                        );
                        if mode == 4 {
                            normal.insert(view);
                        }
                        if mode == 3 {
                            silent.push(view);
                        }
                        shared.dispatch();
                        let original_count = shared.effects();
                        shared.dispatch();
                        shared.submit(who);
                        shared.submit(shared.current);
                        shared.dispatch();
                        assert_eq!(shared.effects(), original_count);
                    }
                    _ => unreachable!(),
                }
            }
            assert_eq!(shared.slot.request.budget.used, MAX);
            assert_eq!(submitted, mode != 0);
            let effect = shared.effects();
            assert_eq!(effect, usize::from(matches!(mode, 2..=4)));
            assert_eq!(shared.slot.request.gate.dispatched, effect == 1);
            if mode <= 4 {
                assert_eq!(f[7] == "true", effect == 1);
            }
            if mode == 1 {
                assert_eq!(f[6], "true");
            }
            let a = &mut totals[mode];
            a[0] += 1;
            a[1] += usize::from(submitted);
            a[2] += effect;
            println!("QUE128,{mode},{sealed},{worker},{yielded},{path},{submitted},{effect}");
        }
    }
    assert_eq!((seen.len(), normal.len(), silent.len()), (104, 8, 24));
    assert!(silent.iter().all(|v| normal.contains(v)));
    println!("SUM128 {totals:?}");
}

#[path = "receipt129.rs"]
mod receipt129;
