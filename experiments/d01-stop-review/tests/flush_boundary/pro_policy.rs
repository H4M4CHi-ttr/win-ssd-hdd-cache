//! Scope: delayed child processing at the 219 decision cut, not a driver.
//! Time checks and effects within each modeled step are serialized.
//! Only the synthetic observer supplies the fresh clock and ownership facts.
use super::*;

fn setup() -> (Recovery193, Report193, ChildProcessed) {
    let msg = Completion {
        parent: 92,
        generation: 8,
        result: Outcome167::Data(66),
    };
    let mut q = Queue {
        pool: Pool::default(),
        owner: Some((92, 3)),
        wait: VecDeque::from([93]),
        order: vec![],
    };
    assert!(q.pool.admit(92, 1) && q.pool.admit(93, 1));
    assert!(q.pool.terminal(msg));
    (
        Recovery193 {
            q,
            charge: Charge {
                outstanding: Some(msg),
                returns: 0,
            },
            expected: msg,
            applied: None,
            applications: 0,
            advances: 0,
        },
        Report193 {
            key: msg,
            issue: 101,
            terminal: true,
        },
        ChildProcessed {
            parent: 92,
            generation: 8,
            issue: 101,
        },
    )
}

fn counts(s: &Recovery193) -> (usize, usize, usize) {
    (s.charge.returns, s.applications, s.advances)
}

#[test]
fn late_or_stale_proof_never_resumes_the_expired_queue() {
    let (mut s, r, p) = setup();
    let stale = ChildProcessed { generation: 7, ..p };
    compare219(&mut s, 7, r, Some(stale));
    compare219(&mut s, 9, r, Some(stale));
    // A self-consistent old pair also fails against the live generation.
    let old = Report193 {
        key: Completion {
            generation: 7,
            ..r.key
        },
        ..r
    };
    compare219(&mut s, 9, old, Some(stale));
    assert_eq!(counts(&s), (0, 0, 0));
    assert_eq!(s.charge.outstanding, Some(r.key));

    // First valid proof is strictly AFTER the deadline (8).
    for now in [9, 10] {
        compare219(&mut s, now, r, Some(p));
        assert_eq!(counts(&s), (1, 0, 0));
        assert_eq!(s.q.owner, Some((92, 3)));
        assert!(s.applied.is_none() && s.charge.outstanding.is_none());
        assert_eq!(s.q.pool.cells[&92].0, vec![r.key]);
    }
}

#[test]
fn deadline_during_decision_is_checked_at_the_effect() {
    let (mut blind, r, p) = setup();
    // Fault control: replay the timestamp from the earlier preview.
    compare219(&mut blind, 7, r, Some(p));
    assert_eq!(counts(&blind), (1, 1, 1));

    // Split the 193 projection after 0, 1 or 2 irreversible steps. This
    // fixture has the exact matching report AND proof before the split.
    for progressed in 0..=2 {
        let (mut s, r, p) = setup();
        assert_eq!(
            (p.parent, p.generation, p.issue),
            (r.key.parent, r.key.generation, r.issue)
        );
        for phase in 1..=progressed {
            s.step(phase, Some(r));
        }
        let previous = s.applied;
        // A fresh time sample at the next boundary; expiry wins ties.
        compare219(&mut s, 8, r, Some(p));
        assert_eq!(counts(&s), (1, usize::from(progressed > 0), 0));
        assert_eq!(s.applied, previous);
        assert!(s.charge.outstanding.is_none());
        assert_eq!(s.q.owner, Some((92, 3)));
        assert_eq!(s.q.wait, VecDeque::from([93]));
    }
}

fn stop_cost(s: &Recovery193) -> usize {
    s.q.pool.cells.len()
        + usize::from(s.q.owner.is_some())
        + usize::from(s.charge.outstanding.is_some())
}

#[derive(Default)]
struct Admission {
    expired: bool,
    closed: bool,
    last: u64,
}

impl Admission {
    // A step is serialized with admission. Never derive expiry from a
    // reclaimable charge, and never let a delayed observer reopen admission.
    fn observe(&mut self, s: &Recovery193, now: u64) {
        self.expired |= now >= 8;
        self.closed |= now < self.last || (self.expired && s.advances == 0);
        self.last = self.last.max(now);
    }

    fn cache(&mut self, s: &mut Recovery193, id: u64, now: u64) -> bool {
        self.observe(s, now);
        // The FIFO owner consumes the single terminal slot. While idle,
        // the same slot stays reserved so the next admitted job can finish.
        let reserved = 1 + usize::from(s.charge.outstanding.is_some());
        !self.closed && s.q.pool.admit(id, reserved)
    }

    fn reconcile(
        &mut self,
        s: &mut Recovery193,
        r: Report193,
        proof: Option<ChildProcessed>,
        times: [u64; 3],
    ) {
        for (phase, now) in (1..=3).zip(times) {
            self.observe(s, now);
            let Some(p) = proof else { return };
            if (p.parent, p.generation, p.issue) != (r.key.parent, r.key.generation, r.issue) {
                return;
            }
            if self.expired {
                // Only the private charge. Never apply/advance a late result.
                compare219(s, self.last, r, Some(p));
                return;
            }
            if self.closed {
                return;
            }
            s.step(phase, Some(r));
        }
    }
}

#[test]
fn deadline_interleavings_and_missing_monitor() {
    for monitor in [Some(7), Some(8), None] {
        for times in [[8, 8, 8], [7, 8, 8], [7, 7, 8], [9, 10, 11]] {
            let (mut s, r, p) = setup();
            let mut gate = Admission::default();
            if let Some(t) = monitor {
                gate.observe(&s, t);
            }
            gate.reconcile(&mut s, r, Some(p), times);
            let applied = usize::from(times[0] < 8 && monitor != Some(8));
            assert_eq!(counts(&s), (1, applied, 0));
            assert!(gate.closed && gate.expired);
            assert!(!gate.cache(&mut s, 95, gate.last));
            assert_eq!(s.q.owner, Some((92, 3)));
            gate.reconcile(&mut s, r, Some(p), [12; 3]);
            assert_eq!(counts(&s), (1, applied, 0));
        }
    }
    let (mut s, r, p) = setup();
    let mut gate = Admission::default();
    gate.reconcile(&mut s, r, Some(p), [7; 3]);
    assert_eq!(counts(&s), (1, 1, 1));
    assert!(!gate.closed);
    for proof in [None, Some(ChildProcessed { generation: 7, ..p })] {
        let (mut s, r, _) = setup();
        let mut gate = Admission::default();
        for now in 8..=12 {
            gate.reconcile(&mut s, r, proof, [now; 3]);
            assert!(!gate.cache(&mut s, 95, now));
            assert!(gate.closed && gate.expired);
            assert_eq!(counts(&s), (0, 0, 0));
        }
    }
}

#[test]
fn exhausted_evidence_budget_stops_new_work_not_terminal_progress() {
    for late in [false, true] {
        let (mut s, r, p) = setup();
        let mut admission = Admission::default();
        // Queue 92 + waiting 93 + FIFO owner + private charge exhaust all four.
        // No credit loan from the independent preallocated terminal pool.
        assert_eq!(stop_cost(&s), LIMIT);
        assert!(!admission.cache(&mut s, 94, 7));
        // Two preexisting independent jobs (different domain, no shared
        // ranges, dependency or slot with 92/93) plus one serialized terminal.
        // Independent capacity 3. Total upper bound in this fixture is 7.
        let mut independent = Pool::default();
        let jobs = [101, 102];
        let terminal_limit = jobs.len() + 1;
        for id in jobs {
            assert!(!s.q.pool.cells.contains_key(&id));
            assert!(independent.admit(id, LIMIT - terminal_limit + 1));
        }
        assert!(!independent.admit(103, LIMIT - terminal_limit + 1));
        for now in 8..=12 {
            compare219(&mut s, now, r, None);
            admission.observe(&s, now);
            assert!(admission.closed);
            assert!(!admission.cache(&mut s, 95, now));
            assert_eq!(counts(&s), (0, 0, 0));
            assert_eq!(stop_cost(&s), LIMIT);
        }
        for id in jobs {
            assert!(independent.terminal(Completion {
                parent: id,
                ..r.key
            }));
            assert!(independent.peak <= terminal_limit);
            assert!(stop_cost(&s) + independent.peak <= LIMIT + terminal_limit);
        }
        assert_eq!(independent.peak, terminal_limit);
        assert_eq!(s.charge.outstanding, Some(r.key));
        if late {
            compare219(&mut s, 13, r, Some(p));
        }
        admission.observe(&s, 13);
        assert_eq!(counts(&s), (usize::from(late), 0, 0));
        assert_eq!(s.charge.outstanding.is_some(), !late);
        assert_eq!(stop_cost(&s), LIMIT - usize::from(late));
        assert!(admission.closed && !admission.cache(&mut s, 95, 13));
        assert_eq!(s.q.owner, Some((92, 3)));
        assert_eq!(s.q.wait, VecDeque::from([93]));
        assert!(s.q.pool.cells[&93].0.is_empty());
    }
}

#[test]
fn deadline_charge_first_cannot_admit_95() {
    let (mut s, r, p) = setup();
    let mut mode = Admission::default();
    compare219(&mut s, 8, r, Some(p));
    // Try before any monitor runs, then deliver the delayed observation.
    assert!(!mode.cache(&mut s, 95, 8));
    mode.observe(&s, 8);
    assert_eq!(s.q.owner, Some((92, 3)));
    assert_eq!(counts(&s), (1, 0, 0));
    assert!(!mode.cache(&mut s, 95, 8));
}

#[test]
fn idle_fifo_still_reserves_one_terminal_slot() {
    let (mut s, r, p) = setup();
    let mut gate = Admission::default();
    gate.reconcile(&mut s, r, Some(p), [7; 3]);
    assert_eq!(s.q.owner, Some((93, 4)));
    assert!(s.q.effect((93, 4), r.key.result));
    assert!(s.q.handoff((93, 4)));
    assert_eq!(s.q.owner, None);
    assert!(s.charge.outstanding.is_none());
    assert!(gate.cache(&mut s, 95, 7));
    let second = gate.cache(&mut s, 96, 7);
    let progressed = s.q.pool.terminal(Completion {
        parent: 95,
        ..r.key
    });
    assert_eq!((second, progressed), (false, true));
    assert_eq!(s.q.pool.peak, LIMIT);
}
