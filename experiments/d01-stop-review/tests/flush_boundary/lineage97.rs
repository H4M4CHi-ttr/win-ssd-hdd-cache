//! Trace only declared ancestry. Never infer physical independence.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Link {
    id: u8,
    parent: Option<u8>,
    subject: Subject,
    before: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Trace {
    alias: u8,
    origin: Origin,
    links: [Option<Link>; 3], // capture, ordering, export
}
fn trace(r: Record, alias: u8, ids: [u8; 3]) -> Trace {
    let links = std::array::from_fn(|j| {
        Some(Link {
            id: ids[j],
            parent: j.checked_sub(1).map(|k| ids[k]),
            subject: r.receipt.subject,
            before: r.receipt.prior,
        })
    });
    Trace {
        alias,
        origin: r.origin,
        links,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Missing,
    ForeignFlush,
    Conflict,
    Shared,
    Unverified,
}
fn inspect(run: usize, m: usize, known: usize, pair: [Trace; 2]) -> Status {
    use Status::*;
    let mut seen = BTreeMap::new();
    let mut shared = false;
    let mut values = vec![];
    for t in pair {
        let mut parent = None;
        let mut path = BTreeSet::new();
        let mut value = None;
        for item in t.links {
            let Some(node) = item else { return Missing };
            if node.subject.flush != FLUSH {
                return ForeignFlush;
            }
            let receipt = Receipt {
                subject: node.subject,
                prior: node.before,
            };
            if assess(run, m, known, &[receipt]) == Decision::WrongSubject
                || node.parent != parent
                || !path.insert(node.id)
                || value.is_some_and(|v| v != node.before)
            {
                return Conflict;
            }
            if let Some(previous) = seen.insert(node.id, node) {
                if previous != node {
                    return Conflict;
                }
                shared = true;
            }
            value = Some(node.before);
            parent = Some(node.id);
        }
        values.push(value);
    }
    if values[0] != values[1] {
        return Conflict;
    }
    if shared || pair[0].origin == pair[1].origin {
        return Shared;
    }
    // A disjoint description is only an absence of recorded sharing.
    Unverified
}
#[derive(Default)]
pub(super) struct Audit([[usize; 5]; 10]);
impl Audit {
    pub(super) fn check(&mut self, run: usize, m: usize, known: usize, o: Order, faulty: Order) {
        use Status::*;
        let a = trace(snapshot(o, run, m, FLUSH), 1, [1, 2, 3]);
        let b = trace(position(o, run, m, F1_END), 2, [4, 5, 6]);
        let shared = trace(position(o, run, m, F1_END), 9, [1, 7, 8]);
        let copied = trace(position(o, run, m, F1_END), 10, [1, 2, 9]);
        let mut absent = b;
        absent.links[0] = None;
        let mut broken = b;
        broken.links[2].as_mut().unwrap().parent = Some(1);
        let mut duplicate = b;
        duplicate.links[1].as_mut().unwrap().id = 2;
        let wrong = trace(position(o, run, m, F2_END), 2, [4, 5, 6]);
        let x = trace(snapshot(faulty, run, m, FLUSH), 1, [1, 2, 3]);
        let y = trace(position(faulty, run, m, F1_END), 2, [4, 5, 6]);
        let mut renamed = b;
        renamed.alias = a.alias;
        // Counterfactual: at the same run and binding, the actual event
        // order could instead be faulty, with both recorders accurate.
        let mut alternate = o;
        let j = [8, 16, 32].iter().position(|&v| v == m).unwrap();
        let idx = |v| o.iter().position(|&e| e == v).unwrap();
        alternate.swap(idx(j), idx(F1_END));
        let alternate_traces = [
            trace(snapshot(alternate, run, m, FLUSH), 1, [1, 2, 3]),
            trace(position(alternate, run, m, F1_END), 2, [4, 5, 6]),
        ];
        assert!([x, y] == alternate_traces);
        assert_ne!(a.links[0].unwrap().before, x.links[0].unwrap().before);
        assert_ne!(
            assess(run, m, known, &[snapshot(o, run, m, FLUSH).receipt]),
            assess(run, m, known, &[snapshot(alternate, run, m, FLUSH).receipt])
        );
        for (id, (pair, status)) in [
            ([a, b], Unverified),
            ([a, renamed], Unverified),
            ([a, shared], Shared),
            ([a, copied], Shared),
            ([a, absent], Missing),
            ([a, broken], Conflict),
            ([a, duplicate], Conflict),
            ([a, y], Conflict),
            ([a, wrong], ForeignFlush),
            ([x, y], Unverified),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(inspect(run, m, known, pair), status);
            assert_eq!(inspect(run, m, known, [pair[1], pair[0]]), status);
            let index = match status {
                Shared => 0,
                Missing => 1,
                Conflict => 2,
                ForeignFlush => 3,
                Unverified => 4,
            };
            self.0[id][index] += 1;
        }
    }
    pub(super) fn report(self) {
        for (name, [s, m, c, f, u]) in [
            "separate_labels",
            "same_alias",
            "common_capture",
            "common_transform",
            "missing_capture",
            "broken_parent",
            "id_conflict",
            "order_conflict",
            "other_flush",
            "hidden_common",
        ]
        .into_iter()
        .zip(self.0)
        {
            assert_eq!(s + m + c + f + u, 3160);
            println!("SRC97,{name},{s},{m},{c},{f},{u}");
        }
    }
}

#[path = "stop98.rs"]
mod stop98;
