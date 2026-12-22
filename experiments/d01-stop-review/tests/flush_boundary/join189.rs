//! Unknown head keeps its cell AND its temporary unit. A separate unit
//! must already belong to the follower. Queue positions never change.
//! Dependencies are complete transitive sets for a single serialized cut.
use super::*;
struct Scope {
    span: Option<(u64, u64)>,
    dependencies: Option<u64>,
    slot: Option<u64>,
}
fn separate(a: &Scope, b: &Scope) -> bool {
    let (Some((l, r)), Some((x, y)), Some(d), Some(e), Some(s), Some(t)) = (
        a.span,
        b.span,
        a.dependencies,
        b.dependencies,
        a.slot,
        b.slot,
    ) else {
        return false;
    };
    l < r && x < y && (r <= x || y <= l) && d & e == 0 && s != t
}
fn advance(
    q: &mut Queue,
    scopes: &BTreeMap<u64, Scope>,
    dedicated: Option<(u64, u64)>,
    msg: Completion,
) -> bool {
    let Some((head, _)) = q.owner else {
        return false;
    };
    let Some((id, slot)) = dedicated else {
        return false;
    };
    if id != msg.parent || q.pool.cells.len() + 2 > LIMIT || !q.wait.contains(&id) {
        return false;
    }
    let Some(target) = scopes.get(&id) else {
        return false;
    };
    if target.slot != Some(slot) || !q.pool.cells.get(&id).is_some_and(|c| c.0.is_empty()) {
        return false;
    }
    let prior = std::iter::once(head).chain(q.wait.iter().copied().take_while(|i| *i != id));
    if !prior
        .into_iter()
        .all(|i| scopes.get(&i).is_some_and(|s| separate(s, target)))
    {
        return false;
    }
    q.pool.peak = q.pool.peak.max(q.pool.cells.len() + 2);
    q.pool.terminal(msg)
}
#[test]
fn independent_follower_with_pinned_head() {
    for applied in [false, true] {
        for result in [Outcome167::Data(66), Outcome167::Failed] {
            for case in [
                "dedicated",
                "same_range",
                "overlap",
                "same_slot",
                "shared",
                "unknown_dependency",
                "unknown_range",
                "unreserved",
                "other_owner",
                "full",
            ] {
                let mut q = Queue {
                    pool: Pool::default(),
                    owner: Some((91, 2)),
                    wait: VecDeque::from([92]),
                    order: vec![],
                };
                for id in [91, 92] {
                    assert!(q.pool.admit(id, 1));
                }
                if case == "full" {
                    assert!(q.pool.admit(93, 1));
                    q.wait.push_back(93);
                }
                let msg = |parent| Completion {
                    parent,
                    generation: 8,
                    result,
                };
                // Hidden history; the decision never reads the head result.
                if applied {
                    assert!(q.pool.terminal(msg(91)));
                }
                let mut b = Scope {
                    span: Some((2, 4)),
                    dependencies: Some(12),
                    slot: Some(2),
                };
                let mut spare = Some((92, 2));
                match case {
                    "same_range" => b.span = Some((0, 2)),
                    "overlap" => b.span = Some((1, 3)),
                    "same_slot" => {
                        b.slot = Some(1);
                        spare = Some((92, 1));
                    }
                    "shared" => b.dependencies = Some(6),
                    "unknown_dependency" => b.dependencies = None,
                    "unknown_range" => b.span = None,
                    "unreserved" => spare = None,
                    "other_owner" => spare = Some((93, 2)),
                    _ => {}
                }
                let scopes = BTreeMap::from([
                    (
                        91,
                        Scope {
                            span: Some((0, 2)),
                            dependencies: Some(3),
                            slot: Some(1),
                        },
                    ),
                    (92, b),
                ]);
                let before = (
                    q.owner,
                    q.wait.clone(),
                    q.order.clone(),
                    q.pool.cells[&91].0.clone(),
                );
                assert!(!q.service((91, 2), Evidence::Unknown, result));
                let done = advance(&mut q, &scopes, spare, msg(92));
                assert!(!advance(&mut q, &scopes, spare, msg(92)));
                assert_eq!(done, case == "dedicated");
                assert_eq!(q.pool.cells[&92].0.len(), usize::from(done));
                assert_eq!(
                    before,
                    (
                        q.owner,
                        q.wait.clone(),
                        q.order.clone(),
                        q.pool.cells[&91].0.clone()
                    )
                );
                if case == "full" {
                    assert!(q.pool.cells[&93].0.is_empty());
                }
                let peak = q.pool.peak.max(q.pool.cells.len() + 1);
                assert!(peak <= LIMIT);
                println!("JON189,{applied},{result:?},{case},{done},{peak}");
            }
        }
    }
}

#[path = "join190.rs"]
mod join190;
