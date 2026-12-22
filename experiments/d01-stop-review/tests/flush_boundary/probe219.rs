use super::*;
// Comparison only. Processing evidence comes from a separate synthetic source.
// Its independence, binding and the serialized time cut are assumptions.
#[derive(Clone, Copy)]
struct ChildProcessed {
    parent: u64,
    generation: u64,
    issue: u64,
}
fn compare219(s: &mut Recovery193, now: u64, report: Report193, proof: Option<ChildProcessed>) {
    let Some(p) = proof else { return };
    if (p.parent, p.generation, p.issue) != (report.key.parent, report.key.generation, report.issue)
    {
        return;
    }
    deliver(s, now, 8, report, true);
}

#[test]
fn delayed_processing219() {
    let msg = Completion {
        parent: 92,
        generation: 8,
        result: Outcome167::Data(66),
    };
    let report = Report193 {
        key: msg,
        issue: 101,
        terminal: true,
    };
    let witness = ChildProcessed {
        parent: 92,
        generation: 8,
        issue: 101,
    };
    for (case, arrival) in [
        ("before", Some(7)),
        ("deadline", Some(8)),
        ("missing", None),
    ] {
        let mut q = Queue {
            pool: Pool::default(),
            owner: Some((92, 3)),
            wait: VecDeque::from([93]),
            order: vec![],
        };
        assert!(q.pool.admit(92, 2) && q.pool.admit(93, 2));
        assert!(q.pool.terminal(msg));
        let mut s = Recovery193 {
            q,
            charge: Charge {
                outstanding: Some(msg),
                returns: 0,
            },
            expected: msg,
            applied: None,
            applications: 0,
            advances: 0,
        };
        for (step, now) in [6, 7, 7, 8, 8, 9].into_iter().enumerate() {
            let proof = arrival.filter(|&tick| now >= tick).map(|_| witness);
            compare219(&mut s, now, report, proof);
            let expected = match case {
                "before" if step >= 1 => (1, 1, 1),
                "deadline" if step >= 3 => (1, 0, 0),
                _ => (0, 0, 0),
            };
            assert_eq!((s.charge.returns, s.applications, s.advances), expected);
            assert_eq!(
                s.charge.outstanding,
                if expected.0 == 0 { Some(msg) } else { None }
            );
            assert_eq!(s.applied, if expected.1 == 1 { Some(msg) } else { None });
            assert_eq!(
                s.q.owner,
                Some(if expected.2 == 1 { (93, 4) } else { (92, 3) })
            );
            assert_eq!(s.q.wait.is_empty(), expected.2 == 1);
            assert_eq!(s.q.pool.cells[&92].0, vec![msg]);
            assert!(s.q.pool.cells[&93].0.is_empty() && s.q.order.is_empty());
            println!(
                "OBS219,{case},{step},{now},{},{},{},{}",
                proof.is_some(),
                s.charge.returns,
                s.applications,
                s.advances
            );
        }
    }
}

#[path = "pro_policy.rs"]
mod pro_policy;
