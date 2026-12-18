//! #112 normalized, synthetic witness records only. No OS APIs and no live
//! decoder. See docs/contracts/d01-open-observation.md for trust boundaries.
use super::{Door, GET_LAYOUT, GROW, Object, Subject, UPDATE};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Alias {
    NumberedDisk,
    DiskInterface,
    PartitionInterface,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Route {
    boot: u16,
    owner: u16,
    parent: u16,
    object: Object,
    alias: Alias,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Key {
    route: Route,
    birth: u16,
    handle: u16,
    request: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct OpenArgs {
    desired: u32,
    share: u32,
    options: u32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Operation {
    Open(OpenArgs),
    Control(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Status {
    Success,
    AccessDenied,
    NotSupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Event {
    Start,
    Candidate(Option<u32>), // observed DesiredAccess, on this CREATE only
    Pass,                   // ownership handoff, not an IOCTL completion
    LocalFailure,           // ordinary local failure with no policy reason
    PolicyDenied,           // the independent test fixture has a distinct action record
    NextAccepted,
    NextTerminal(Status),
    CandidateTerminal(Status),
    CallerTerminal(Status),
}

#[derive(Clone, Copy, Debug)]
struct Receipt {
    key: Key,
    operation: Operation,
    id: u16,
    // A causal witness, not a timestamp or the preceding line in a log.
    follows: Option<u16>,
    event: Event,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mark {
    Seen(u16),     // independently matched receipt in this operation
    OtherConsumer, // observed entry into an earlier effect-capable handler
}
use Mark::{OtherConsumer, Seen};

// This is external evidence about the first capable receiver. No such
// receipt can be constructed just from the P04 FIFO or an error code.
#[derive(Debug)]
struct Position {
    key: Key,
    operation: Operation,
    // One instrumented order, explicitly sealed. None if it cannot be observed.
    order: Option<Vec<Mark>>,
}

#[derive(Debug)]
struct Window {
    expected: Key,
    operation: Operation,
    before: Route,
    after: Route,
    position: Position,
    receipts: Vec<Receipt>,
    // Supplied independently by issuer, candidate and receiving point.
    sealed: Option<[u16; 3]>,
    dropped: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Finding {
    Crossed(Status),
    LocalRefusal,
    BeforeCandidate(Status),
    Unknown,
}

use Event::*;
use Finding::*;
use Status::*;

impl Finding {
    fn status(self) -> Option<Status> {
        match self {
            Crossed(end) | BeforeCandidate(end) => Some(end),
            LocalRefusal => Some(AccessDenied),
            Unknown => None,
        }
    }
}

const GET_NUMBER: u32 = 0x002d_1080;
const READ: u32 = 0x8000_0000;
const WRITE: u32 = 0x4000_0000;
fn route(who: Subject, alias: Alias) -> Route {
    let parent = match who {
        Subject::Hdd => 10,
        Subject::Ssd => 20,
        Subject::System => 30,
    };
    let (door, instance) = match alias {
        Alias::PartitionInterface => (Door::Partition, 2),
        _ => (Door::Whole, 1),
    };
    Route {
        boot: 4,
        owner: 3,
        parent,
        alias,
        object: Object {
            subject: who,
            door,
            generation: 7,
            instance,
        },
    }
}

// The expected set comes from this fixed synthetic fixture, never from
// the list of interfaces that happened to be visible to the caller.
pub(super) fn fixture_routes(who: Subject) -> [Route; 3] {
    [
        Alias::NumberedDisk,
        Alias::DiskInterface,
        Alias::PartitionInterface,
    ]
    .map(|alias| route(who, alias))
}

// Return observations in parent-name, parent-interface, child order.
// The three expected keys are distinct. Exact cardinality plus one
// match for every key rules out duplicate and unexpected rows as well.
pub(super) fn match_routes<T: std::marker::Copy>(
    who: Subject,
    rows: &[(Route, T)],
) -> Option<[T; 3]> {
    if who == Subject::System || rows.len() != 3 {
        return None;
    }
    let [numbered, interface, child] = fixture_routes(who);
    let get = |key| {
        rows.iter()
            .find(|(r, _)| *r == key)
            .map(|(_, proof)| *proof)
    };
    Some([get(numbered)?, get(interface)?, get(child)?])
}

#[test]
fn coverage_requires_the_same_owner_boot_and_object_at_every_alias() {
    for who in [Subject::Hdd, Subject::Ssd] {
        let [n, i, c] = fixture_routes(who);
        let good = [(n, 1), (i, 2), (c, 3)];
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            assert_eq!(match_routes(who, &order.map(|k| good[k])), Some([1, 2, 3]));
        }
        for k in 0..3 {
            let r = good[k].0;
            let bad = [
                Route {
                    boot: r.boot + 1,
                    ..r
                },
                Route {
                    owner: r.owner + 1,
                    ..r
                },
                Route {
                    parent: r.parent + 1,
                    ..r
                },
                Route {
                    object: Object {
                        generation: r.object.generation + 1,
                        ..r.object
                    },
                    ..r
                },
                Route {
                    object: Object {
                        instance: r.object.instance + 1,
                        ..r.object
                    },
                    ..r
                },
                Route {
                    object: Object {
                        door: Door::Volume,
                        ..r.object
                    },
                    ..r
                },
                Route {
                    object: Object {
                        subject: Subject::System,
                        ..r.object
                    },
                    ..r
                },
                route(Subject::System, r.alias),
                good[(k + 1) % 3].0,
            ];
            for wrong in bad {
                let mut input = good;
                input[k].0 = wrong;
                assert_eq!(match_routes(who, &input), None, "{k} {wrong:?}");
            }
        }
        // A whole coherent set from a different boot still cannot
        // complete the intended observation.
        let stale = good.map(|(r, x)| {
            (
                Route {
                    boot: r.boot + 1,
                    ..r
                },
                x,
            )
        });
        assert_eq!(match_routes(who, &stale), None);
        let other = if who == Subject::Hdd {
            Subject::Ssd
        } else {
            Subject::Hdd
        };
        assert_eq!(match_routes(other, &good), None);
    }
    let os = fixture_routes(Subject::System).map(|r| (r, 0));
    assert_eq!(match_routes(Subject::System, &os), None);
}

fn key(path: Route) -> Key {
    Key {
        route: path,
        birth: 65,
        handle: 9,
        request: 1,
    }
}
fn open(desired: u32) -> Operation {
    Operation::Open(OpenArgs {
        desired,
        share: 3,
        options: 0,
    })
}

// Independent fixture builder. The checker must not rely on event order in
// this vector, on the numeric order of IDs, or on a common wall clock.
fn capture(k: Key, op: Operation, local: bool, end: Status) -> Window {
    let mut path = vec![Start, Candidate(None)];
    if local {
        path.push(PolicyDenied);
    } else {
        path.extend([Pass, NextAccepted, NextTerminal(end)]);
    }
    path.extend([CandidateTerminal(end), CallerTerminal(end)]);
    let ids = [31, 12, 29, 55, 20, 32, 5];
    let mut receipts: Vec<_> = path
        .into_iter()
        .enumerate()
        .map(|(i, event)| Receipt {
            key: k,
            operation: op,
            event,
            id: ids[i],
            follows: i.checked_sub(1).map(|n| ids[n]),
        })
        .collect();
    receipts.reverse();
    Window {
        expected: k,
        operation: op,
        before: k.route,
        after: k.route,
        position: Position {
            key: k,
            operation: op,
            order: Some(if local {
                vec![Seen(31), Seen(12), Seen(29), Seen(20)]
            } else {
                vec![Seen(31), Seen(12), Seen(29), Seen(55), Seen(5)]
            }),
        },
        receipts,
        sealed: Some([2, 3, if local { 0 } else { 2 }]),
        dropped: 0,
    }
}

fn known_route(r: Route) -> bool {
    r.boot != 0
        && r.owner != 0
        && r.parent != 0
        && r.object.generation != 0
        && r.object.instance != 0
        && r.object.subject != Subject::System
        && matches!(
            (r.object.door, r.alias),
            (Door::Whole, Alias::NumberedDisk | Alias::DiskInterface)
                | (Door::Partition, Alias::PartitionInterface)
        )
}

fn judge(w: &Window) -> Finding {
    let k = w.expected;
    if w.dropped != 0
        || !known_route(k.route)
        || k.birth == 0
        || k.handle == 0
        || k.request == 0
        || k.route != w.before
        || k.route != w.after
        || k != w.position.key
        || w.operation != w.position.operation
    {
        return Unknown;
    }
    let Some([2, c @ (0 | 3), n @ (0 | 2)]) = w.sealed else {
        return Unknown;
    };
    if w.receipts.len() != 2 + usize::from(c) + usize::from(n) {
        return Unknown;
    }
    // A witnessed chain, not sorting independent timestamps. Every receipt
    // has one place in it. A branch, replay, omission or orphan is ambiguous.
    let mut link = None;
    let mut chain = Vec::new();
    let mut seen = Vec::new();
    for _ in 0..w.receipts.len() {
        let mut candidates = w.receipts.iter().filter(|e| e.follows == link);
        let Some(r) = candidates.next() else {
            return Unknown;
        };
        if candidates.next().is_some()
            || (matches!(r.event, Candidate(Some(_))) && !matches!(r.operation, Operation::Open(_)))
            || r.key != k
            || r.operation != w.operation
            || r.id == 0
            || w.receipts.iter().filter(|q| q.id == r.id).count() != 1
        {
            return Unknown;
        }
        if !matches!(r.event, NextTerminal(_) | CandidateTerminal(_)) {
            seen.push(Seen(r.id));
        }
        link = Some(r.id);
        chain.push(r.event);
    }
    let result = match chain.as_slice() {
        [
            Start,
            Candidate(_),
            Pass,
            NextAccepted,
            NextTerminal(a),
            CandidateTerminal(b),
            CallerTerminal(c),
        ] if a == b && b == c => Crossed(*c),
        [
            Start,
            Candidate(_),
            PolicyDenied,
            CandidateTerminal(AccessDenied),
            CallerTerminal(AccessDenied),
        ] => LocalRefusal,
        [Start, NextAccepted, NextTerminal(a), CallerTerminal(b)] if a == b => BeforeCandidate(*b),
        _ => return Unknown,
    };
    let Some(observed) = &w.position.order else {
        return Unknown;
    };
    if !matches!(result, BeforeCandidate(_)) && *observed == seen {
        return result;
    }
    seen.insert(1, OtherConsumer);
    if *observed == seen {
        result.status().map_or(Unknown, BeforeCandidate)
    } else {
        Unknown
    }
}

#[test]
fn no_lower_receipt_and_an_error_are_not_proof_of_our_refusal() {
    let k = key(route(Subject::Hdd, Alias::DiskInterface));
    let mut w = capture(k, open(READ), true, AccessDenied);
    assert_eq!(judge(&w), LocalRefusal);
    w.position.order.as_mut().unwrap().insert(1, OtherConsumer);
    assert_eq!(judge(&w), BeforeCandidate(AccessDenied));
    w.position.order = None;
    assert_eq!(judge(&w), Unknown);
    w = capture(k, open(READ), true, AccessDenied);
    // The same local status could have come from another policy or fault.
    w.receipts[2].event = LocalFailure;
    assert_eq!(judge(&w), Unknown);
    w.receipts.retain(|r| r.event != LocalFailure);
    assert_eq!(judge(&w), Unknown);
}

#[test]
fn a_lower_error_is_not_a_local_veto_and_a_call_above_the_gate_is_not_covered() {
    for subject in [Subject::Hdd, Subject::Ssd] {
        for alias in [
            Alias::NumberedDisk,
            Alias::DiskInterface,
            Alias::PartitionInterface,
        ] {
            let k = key(route(subject, alias));
            for op in [
                open(0),
                open(READ),
                open(READ | WRITE),
                Operation::Control(GET_LAYOUT),
                Operation::Control(UPDATE),
                Operation::Control(GROW),
            ] {
                for status in [Success, AccessDenied, NotSupported] {
                    let mut data = capture(k, op, false, status);
                    assert_eq!(judge(&data), Crossed(status));
                    data.position
                        .order
                        .as_mut()
                        .unwrap()
                        .insert(1, OtherConsumer);
                    assert_eq!(judge(&data), BeforeCandidate(status));
                    data.position.order = None;
                    assert_eq!(judge(&data), Unknown);
                }
                assert_eq!(judge(&capture(k, op, true, AccessDenied)), LocalRefusal);
                assert_eq!(judge(&capture(k, op, true, Success)), Unknown);
            }
        }
    }
    let system = key(route(Subject::System, Alias::NumberedDisk));
    assert_eq!(judge(&capture(system, open(READ), false, Success)), Unknown);
}

#[test]
fn the_rejected_and_forwarded_paths_both_require_complete_one_to_one_receipts() {
    let k = key(route(Subject::Hdd, Alias::PartitionInterface));
    for local in [false, true] {
        let fresh = || capture(k, open(READ), local, AccessDenied);
        for i in 0..fresh().receipts.len() {
            let mut w = fresh();
            w.receipts.remove(i);
            assert_eq!(judge(&w), Unknown);
            let mut w = fresh();
            w.receipts.push(w.receipts[i]);
            assert_eq!(judge(&w), Unknown);
            let mut w = fresh();
            w.receipts[i].follows = Some(w.receipts[i].id);
            assert_eq!(judge(&w), Unknown);
            let mut w = fresh();
            w.receipts[i].id = 0;
            assert_eq!(judge(&w), Unknown);
            let mut w = fresh();
            w.receipts[i].key.route.object.instance += 1;
            assert_eq!(judge(&w), Unknown);
        }
        let mut w = fresh();
        w.receipts[1] = w.receipts[2];
        assert_eq!(judge(&w), Unknown); // same count, duplicate
        let mut w = fresh();
        w.receipts[0].event = CallerTerminal(Success);
        assert_eq!(judge(&w), Unknown);
        let mut w = fresh();
        w.receipts[0].operation = open(0);
        assert_eq!(judge(&w), Unknown);
        let mut w = fresh();
        w.dropped = 1;
        assert_eq!(judge(&w), Unknown);
        let mut w = fresh();
        w.position.order.as_mut().unwrap().swap(1, 2);
        assert_eq!(judge(&w), Unknown);
        let mut w = fresh();
        w.sealed = None;
        assert_eq!(judge(&w), Unknown);
        let mut w = fresh();
        w.sealed = Some([2, 3, 1]);
        assert_eq!(judge(&w), Unknown);
    }
}

#[test]
fn agreement_on_a_name_and_shape_cannot_substitute_for_a_bound_parent_or_generation() {
    let k = key(route(Subject::Ssd, Alias::PartitionInterface));
    for change in [
        Key {
            route: Route {
                boot: 99,
                ..k.route
            },
            ..k
        },
        Key {
            route: Route {
                parent: 33,
                ..k.route
            },
            ..k
        },
        Key {
            route: Route {
                owner: 1,
                ..k.route
            },
            ..k
        },
        Key {
            route: Route {
                object: Object {
                    generation: 9,
                    ..k.route.object
                },
                ..k.route
            },
            ..k
        },
        Key { birth: 66, ..k },
        Key { request: 2, ..k },
        Key { handle: 8, ..k },
    ] {
        let mut snapshot = capture(k, open(READ), false, Success);
        snapshot.position.key = change;
        assert_eq!(judge(&snapshot), Unknown);
        snapshot.position.key = k;
        snapshot.receipts[1].key = change;
        assert_eq!(judge(&snapshot), Unknown);
        if change.route != k.route {
            snapshot.receipts[1].key = k;
            snapshot.after = change.route;
            assert_eq!(judge(&snapshot), Unknown);
        }
    }
}

// One preselected open, at most one duplicate and one later operation.
// The IDs are a normalized crosswalk supplied by the witness, never OS
// handle values. Two handles can share an open but have different grants.
#[derive(Clone, Copy, Debug)]
enum Life {
    Grant {
        create: Key,
        granted: Option<u32>,
    },
    Copy {
        source: u16,
        other: u16,
        granted: Option<u32>,
        same_object: Option<bool>,
    },
    Use(Key),
    Result(Key),
    Closed(u16),
    Cleanup(u16),
    ObjectGone(u16),
    EffectsSettled(Key),
}

struct Crosswalk {
    opening: Window,
    control: Window,
    same_interval: bool,
    life: Vec<Life>,
}
use Life::*;

#[derive(Debug, PartialEq, Eq)]
struct Linked {
    opening: Finding,
    requested: u32,
    candidate_desired: Option<u32>,
    granted: Option<u32>,
    reused: bool,
    control: Finding,
}

fn pair(duplicate: bool) -> Crosswalk {
    build_pair(route(Subject::Hdd, Alias::PartitionInterface), duplicate)
}

fn attach_sample(w: &mut Window, mask: Option<u32>) {
    let receipt = w
        .receipts
        .iter_mut()
        .find(|r| matches!(r.event, Candidate(_)))
        .unwrap();
    receipt.event = Candidate(mask);
}

fn build_pair(target: Route, duplicate: bool) -> Crosswalk {
    let initial = key(target);
    let later = Key {
        request: 2,
        handle: if duplicate { 13 } else { 9 },
        ..initial
    };
    let mut life = vec![Grant {
        create: initial,
        granted: Some(3),
    }];
    if duplicate {
        life.extend([
            Copy {
                source: 9,
                other: 13,
                granted: Some(1),
                same_object: Some(true),
            },
            Closed(9),
        ]);
    }
    life.extend([
        Use(later),
        Result(later),
        Closed(later.handle),
        Cleanup(initial.birth),
        ObjectGone(initial.birth),
        EffectsSettled(initial),
        EffectsSettled(later),
    ]);
    let mut opening = capture(initial, open(READ | WRITE), false, Success);
    attach_sample(&mut opening, Some(3));
    Crosswalk {
        opening,
        control: capture(later, Operation::Control(GET_NUMBER), false, Success),
        same_interval: true,
        life,
    }
}
fn link(w: &Crosswalk) -> Option<Linked> {
    let Operation::Open(args) = w.opening.operation else {
        return None;
    };
    let Operation::Control(code) = w.control.operation else {
        return None;
    };
    let (a, b) = (w.opening.expected, w.control.expected);
    let opening = judge(&w.opening);
    let control = judge(&w.control);
    if !w.same_interval
        || a.route != b.route
        || a.birth != b.birth
        || a.request == b.request
        || opening.status() != Some(Success)
        || control == Unknown
    {
        return None;
    }

    // Canonical experiment only. Other legal OS orders do not qualify this
    // sample. A terminal on the open alone never settles derived effects.
    let [
        Grant {
            create,
            granted: original,
        },
        rest @ ..,
    ] = w.life.as_slice()
    else {
        return None;
    };
    if *create != a {
        return None;
    }
    let reused = a.handle != b.handle;
    let (granted, tail) = if reused {
        let [
            Copy {
                source,
                other,
                granted,
                same_object: Some(true),
            },
            Closed(closed),
            tail @ ..,
        ] = rest
        else {
            return None;
        };
        if (*source, *other, *closed) != (a.handle, b.handle, a.handle) {
            return None;
        }
        (*granted, tail)
    } else {
        (*original, rest)
    };
    let [
        Use(u),
        Result(v),
        Closed(h),
        Cleanup(c),
        ObjectGone(g),
        EffectsSettled(first),
        EffectsSettled(last),
    ] = tail
    else {
        return None;
    };
    // Separate end-of-window certificates. Either ordering is acceptable,
    // but one issued for the query says nothing about effects of CREATE.
    if (*u, *v, *h, *c, *g) != (b, b, b.handle, a.birth, a.birth)
        || ![(a, b), (b, a)].contains(&(*first, *last))
    {
        return None;
    }
    // A known user-mode IOCTL must have passed the access check even to
    // reach a local refusal. Never infer grant from the resulting status.
    let needed = (code >> 14) & 3;
    if needed != 0 && granted.is_none_or(|mask| mask & needed != needed) {
        return None;
    }
    Some(Linked {
        opening,
        requested: args.desired,
        candidate_desired: w.opening.receipts.iter().find_map(|r| match r.event {
            Candidate(value) => value,
            _ => None,
        }),
        granted,
        reused,
        control,
    })
}

#[test]
fn a_duplicate_has_its_own_grant_but_not_a_new_create() {
    let mut w = pair(true);
    let expected = Linked {
        opening: Crossed(Success),
        requested: READ | WRITE,
        candidate_desired: Some(3),
        granted: Some(1),
        reused: true,
        control: Crossed(Success),
    };
    assert_eq!(link(&w), Some(expected));
    attach_sample(&mut w.opening, None);
    let Copy { granted, .. } = &mut w.life[1] else {
        unreachable!()
    };
    *granted = None;
    let linked = link(&w).unwrap();
    assert_eq!((linked.candidate_desired, linked.granted), (None, None));
    assert_eq!(link(&pair(false)).unwrap().granted, Some(3));
    attach_sample(&mut w.control, Some(3)); // not a CREATE
    assert_eq!(judge(&w.control), Unknown);
    assert_eq!(link(&w), None);
}

#[test]
fn omission_reuse_and_incomplete_disposition_break_the_join() {
    for dup in [false, true] {
        for i in 0..pair(dup).life.len() {
            let mut w = pair(dup);
            w.life.remove(i);
            assert_eq!(link(&w), None);
            let mut w = pair(dup);
            w.life.insert(i, w.life[i]);
            assert_eq!(link(&w), None);
        }
        let mut w = pair(dup);
        w.same_interval = false;
        assert_eq!(link(&w), None);
        let mut w = pair(dup);
        let later = w.control.expected;
        w.control = capture(
            Key { birth: 1, ..later },
            Operation::Control(GET_NUMBER),
            false,
            Success,
        );
        assert_eq!(link(&w), None);
        let mut w = pair(dup);
        w.life.swap_remove(0);
        assert_eq!(link(&w), None);
        let mut w = pair(dup);
        let n = w.life.len();
        w.life[n - 1] = EffectsSettled(w.opening.expected);
        assert_eq!(link(&w), None);
    }
    for same in [None, Some(false)] {
        let mut w = pair(true);
        let Copy { same_object, .. } = &mut w.life[1] else {
            unreachable!()
        };
        *same_object = same;
        assert_eq!(link(&w), None);
    }
    let mut w = pair(true);
    let k = w.control.expected;
    w.control = capture(k, Operation::Control(GROW), false, Success);
    assert_eq!(link(&w), None); // contradicts the duplicate's read grant
    // For this user-mode path the I/O manager checks the encoded bits
    // before calling the driver. Its refusal cannot be ours.
    w.control = capture(k, Operation::Control(GROW), true, AccessDenied);
    assert_eq!(link(&w), None);
    w.control = capture(k, Operation::Control(GROW), false, AccessDenied);
    assert_eq!(link(&w), None);
    if let Copy { granted, .. } = &mut w.life[1] {
        *granted = None;
    }
    assert_eq!(link(&w), None);
    let mut authorized = pair(false);
    authorized.control = capture(
        authorized.control.expected,
        Operation::Control(GROW),
        true,
        AccessDenied,
    );
    assert_eq!(link(&authorized).unwrap().control, LocalRefusal);
}

#[test]
fn one_observed_create_does_not_locate_a_later_management_operation() {
    for alias in [
        Alias::NumberedDisk,
        Alias::DiskInterface,
        Alias::PartitionInterface,
    ] {
        let k = key(route(Subject::Hdd, alias));
        let creation = capture(k, open(READ), false, Success);
        assert_eq!(judge(&creation), Crossed(Success));
        let k2 = Key { request: 2, ..k };
        let query = capture(k2, Operation::Control(GET_LAYOUT), false, Success);
        let mut refresh = capture(
            Key { request: 3, ..k },
            Operation::Control(UPDATE),
            false,
            Success,
        );
        assert_eq!(judge(&query), Crossed(Success));
        refresh
            .position
            .order
            .as_mut()
            .unwrap()
            .insert(1, OtherConsumer);
        assert_eq!(judge(&refresh), BeforeCandidate(Success));
    }
}

fn route_around_candidate(w: &mut Window) {
    w.receipts
        .retain(|r| !matches!(r.event, Candidate(_) | Pass | CandidateTerminal(_)));
    for r in &mut w.receipts {
        match r.event {
            NextAccepted => r.follows = Some(31),
            CallerTerminal(_) => r.follows = Some(20),
            _ => {}
        }
    }
    w.sealed = Some([2, 0, 2]);
}

// A fully observed path to a separate receiver. Missing records alone can
// never produce the same result, even with a zero candidate count.
#[test]
fn an_independent_receiver_can_refute_coverage_without_a_candidate_record() {
    for alias in [
        Alias::NumberedDisk,
        Alias::DiskInterface,
        Alias::PartitionInterface,
    ] {
        let k = key(route(Subject::Hdd, alias));
        for op in [open(READ), Operation::Control(UPDATE)] {
            let mut w = capture(k, op, false, Success);
            route_around_candidate(&mut w);
            assert_eq!(judge(&w), Unknown); // contradictory independent log
            w.position.order = Some(vec![Seen(31), Seen(55), Seen(5)]);
            assert_eq!(judge(&w), Unknown); // location of the receiving point unknown
            w.position.order.as_mut().unwrap().insert(1, OtherConsumer);
            assert_eq!(judge(&w), BeforeCandidate(Success));
            w.dropped = 1;
            assert_eq!(judge(&w), Unknown);
            w.dropped = 0;
            w.receipts.pop();
            assert_eq!(judge(&w), Unknown);
        }
    }
}

// Preselected STORAGE_DEVICE_NUMBER comparison, separate from arrival.
// The expected binding is supplied by an independent inventory for this
// exact route. A number alone cannot establish the binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Number {
    kind: u32,
    disk: u32,
    partition: u32,
}

#[derive(Clone, Copy)]
struct NumberCheck {
    inventory_route: Route,
    expected: Number,
    reply_to: Key,
    reported: Option<Number>,
    bytes: u32,
}

fn confirmed(w: &Crosswalk, n: NumberCheck) -> Option<Linked> {
    let joined = link(w)?;
    let k = w.control.expected;
    // Restricted fixture: a partitioned disk, whole-disk ordinal zero,
    // known children with nonzero ordinals. Never a system disk.
    let ordinal = n.expected.partition;
    (w.control.operation == Operation::Control(GET_NUMBER)
        && joined.control.status() == Some(Success)
        && n.reply_to == k
        && n.inventory_route == k.route
        && n.bytes == 12
        && n.reported == Some(n.expected)
        && n.expected.kind == 7
        && n.expected.disk != u32::MAX
        && ordinal != u32::MAX
        && ((k.route.object.door == Door::Whole) == (ordinal == 0)))
        .then_some(joined)
}

#[test]
fn a_successful_query_cannot_bind_another_partition_or_a_previous_request() {
    let w = pair(true);
    let k = w.control.expected;
    let expected = Number {
        kind: 7,
        disk: 81,
        partition: 2,
    };
    let n = NumberCheck {
        inventory_route: k.route,
        expected,
        reply_to: k,
        reported: Some(expected),
        bytes: 12,
    };
    assert_eq!(confirmed(&w, n), link(&w));
    assert!(confirmed(&w, n).is_some());
    for wrong in [
        Number {
            kind: 8,
            ..expected
        },
        Number {
            disk: 82,
            ..expected
        },
        Number {
            partition: 3,
            ..expected
        },
        Number {
            partition: u32::MAX,
            ..expected
        },
    ] {
        assert!(
            confirmed(
                &w,
                NumberCheck {
                    reported: Some(wrong),
                    ..n
                }
            )
            .is_none()
        );
    }
    for invalid in [
        Number {
            kind: 8,
            ..expected
        },
        Number {
            disk: u32::MAX,
            ..expected
        },
        Number {
            partition: 0,
            ..expected
        },
        Number {
            partition: u32::MAX,
            ..expected
        },
    ] {
        assert!(
            confirmed(
                &w,
                NumberCheck {
                    expected: invalid,
                    reported: Some(invalid),
                    ..n
                }
            )
            .is_none()
        );
    }
    for bad in [
        NumberCheck {
            reported: None,
            ..n
        },
        NumberCheck { bytes: 8, ..n },
        NumberCheck { bytes: 16, ..n },
        NumberCheck {
            reply_to: w.opening.expected,
            ..n
        },
        NumberCheck {
            inventory_route: Route {
                boot: 99,
                ..k.route
            },
            ..n
        },
        NumberCheck {
            inventory_route: route(Subject::Ssd, Alias::PartitionInterface),
            ..n
        },
    ] {
        assert!(confirmed(&w, bad).is_none());
    }
    for who in [Subject::Hdd, Subject::Ssd] {
        for name in [
            Alias::NumberedDisk,
            Alias::DiskInterface,
            Alias::PartitionInterface,
        ] {
            let target = route(who, name);
            let sample = build_pair(target, false);
            let value = Number {
                kind: 7,
                disk: if who == Subject::Hdd { 81 } else { 82 },
                partition: if name == Alias::PartitionInterface {
                    2
                } else {
                    0
                },
            };
            let marker = NumberCheck {
                inventory_route: target,
                expected: value,
                reply_to: sample.control.expected,
                reported: Some(value),
                bytes: 12,
            };
            assert!(confirmed(&sample, marker).is_some());
        }
    }
    let mut wrong = pair(true);
    for code in [GET_LAYOUT, 0x002d_1084] {
        // GET_DEVICE_NUMBER_EX is a different reply
        wrong.control = capture(k, Operation::Control(code), false, Success);
        assert!(confirmed(&wrong, n).is_none());
        assert!(confirmed(&wrong, NumberCheck { bytes: 40, ..n }).is_none());
    }
    wrong.control = capture(k, Operation::Control(GET_NUMBER), false, AccessDenied);
    assert!(confirmed(&wrong, n).is_none());
    wrong.control = capture(k, Operation::Control(GET_NUMBER), true, AccessDenied);
    assert!(confirmed(&wrong, n).is_none());
}

#[test]
fn both_the_open_and_the_query_must_settle_their_own_effects() {
    for dup in [false, true] {
        let mut w = pair(dup);
        let a = w.opening.expected;
        let n = w.life.len();
        w.life.swap(n - 1, n - 2);
        assert!(link(&w).is_some());
        w.life
            .retain(|r| !matches!(r, EffectsSettled(x) if *x == a));
        assert!(link(&w).is_none());
        assert_eq!(judge(&w.control), Crossed(Success));
    }
}

#[test]
fn prior_handling_preserves_identity_without_inventing_a_create_access_sample() {
    fn marker_for_pair(w: &Crosswalk) -> NumberCheck {
        let value = Number {
            kind: 7,
            disk: 81,
            partition: 2,
        };
        NumberCheck {
            inventory_route: w.opening.expected.route,
            expected: value,
            reply_to: w.control.expected,
            reported: Some(value),
            bytes: 12,
        }
    }

    for (prior_open, prior_control) in [(true, false), (false, true), (true, true)] {
        let mut w = pair(true);
        if prior_open {
            w.opening
                .position
                .order
                .as_mut()
                .unwrap()
                .insert(1, OtherConsumer);
        }
        if prior_control {
            w.control
                .position
                .order
                .as_mut()
                .unwrap()
                .insert(1, OtherConsumer);
        }
        let n = marker_for_pair(&w);
        let joined = confirmed(&w, n).unwrap();
        let at = |prior| {
            if prior {
                BeforeCandidate(Success)
            } else {
                Crossed(Success)
            }
        };
        assert_eq!(joined.opening, at(prior_open));
        assert_eq!(joined.control, at(prior_control));
        assert_eq!(joined.granted, Some(1));

        // Even a fully matched earlier receiver cannot turn a denial into
        // an issued handle or a successful number reply.
        let mut denied = capture(w.control.expected, w.control.operation, false, AccessDenied);
        denied
            .position
            .order
            .as_mut()
            .unwrap()
            .insert(1, OtherConsumer);
        w.control = denied;
        assert_eq!(link(&w).unwrap().control, BeforeCandidate(AccessDenied));
        assert!(confirmed(&w, n).is_none());
        let mut failed = capture(w.opening.expected, w.opening.operation, false, AccessDenied);
        failed
            .position
            .order
            .as_mut()
            .unwrap()
            .insert(1, OtherConsumer);
        w.opening = failed;
        assert!(link(&w).is_none());
    }
    // Same caller result, but the earlier receiver alone handled CREATE.
    // An observation point that saw no CREATE cannot supply its mask.
    let mut no_entry = pair(true);
    route_around_candidate(&mut no_entry.opening);
    no_entry.opening.position.order = Some(vec![Seen(31), OtherConsumer, Seen(55), Seen(5)]);
    let n = marker_for_pair(&no_entry);
    let earlier = confirmed(&no_entry, n).unwrap();
    assert_eq!(earlier.opening, BeforeCandidate(Success));
    assert_eq!(earlier.candidate_desired, None);
    assert_eq!(earlier.granted, Some(1));
}
