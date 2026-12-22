use super::*;
#[test]
fn processed_boundary218() {
    let msg = Completion {
        parent: 92,
        generation: 8,
        result: Outcome167::Data(66),
    };
    let r = Report193 {
        key: msg,
        issue: 101,
        terminal: true,
    };
    for now in [7, 8] {
        for processed in [false, true] {
            let mut q = Queue {
                pool: Pool::default(),
                owner: Some((92, 3)),
                wait: VecDeque::from([93]),
                order: vec![],
            };
            assert!(q.pool.admit(92, 2) && q.pool.admit(93, 2));
            assert!(q.pool.terminal(msg)); // prior effect, not a new parent completion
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
            deliver(&mut s, now, 8, r, processed);
            let expected = match (now, processed) {
                (7, _) => (1, 1, 1),
                (8, true) => (1, 0, 0),
                _ => (0, 0, 0),
            };
            assert_eq!((s.charge.returns, s.applications, s.advances), expected);
            assert_eq!(s.charge.outstanding.is_none(), s.charge.returns == 1);
            assert_eq!(s.applied == Some(msg), s.applications == 1);
            assert_eq!(s.q.owner == Some((93, 4)), s.advances == 1);
            assert_eq!(s.q.pool.cells[&92].0, vec![msg]);
            assert!(s.q.order.is_empty() && s.q.pool.cells[&93].0.is_empty());
            println!(
                "OBS218,{now},8,{processed},{},{},{}",
                s.charge.returns, s.applications, s.advances
            );
        }
    }
}
