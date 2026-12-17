//! #112. A finite cut across the first consumers of layout controls.
//! These are synthetic routes, not a Windows device or an admission API.
use self::{Door::*, Origin::*, Point::*, Subject::*};
#[path = "d01_position/admission.rs"]
mod admission;
#[path = "d01_position/compatibility.rs"]
mod compatibility;
#[path = "d01_position/open_observation.rs"]
mod open_observation;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Subject {
    Hdd,
    Ssd,
    System,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Door {
    Whole,
    Partition,
    Volume,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Object {
    subject: Subject,
    door: Door,
    generation: u8,
    instance: u8, // opaque object token within the generation, not an ordinal
}

// Different paths to the same opened object, plus an independent producer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Origin {
    NewName,
    Interface,
    Held,
    Duplicate,
    Internal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Point {
    Open,
    NoRaw, // stronger alternative in the separate admission experiment
    DiskHead,
    ChildHead,
    VolumeHead,
    AfterTranslation,
}

// SDK 10.0.26100.0. SET_PARTITION_INFO_EX carries replacement attributes,
// not the destination. An identical replacement ID can be sent to unrelated disks.
const SET_INFO_EX: u32 = 0x0007_c04c;
const GROW: u32 = 0x0007_c0d0;
const UPDATE: u32 = 0x0007_0140;
const SET_ATTRIBUTES: u32 = 0x0056_0034;

#[derive(Clone, Copy, Debug)]
enum Rights {
    Read,
    Write,
    ReadWrite,
    Unresolved,
}

#[derive(Clone, Copy, Debug)]
struct Request {
    object: Object,
    origin: Origin,
    access: Rights,
    control: u32,
    new_partition_id: Option<[u8; 16]>, // one field of the synthetic GPT input
}

fn request(subject: Subject, door: Door, origin: Origin, control: u32) -> Request {
    Request {
        object: Object {
            subject,
            door,
            generation: 7,
            instance: 1,
        },
        origin,
        access: Rights::ReadWrite,
        control,
        new_partition_id: (control == SET_INFO_EX).then_some([0x53; 16]),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Event {
    OpenDenied,
    ControlDenied,
    Consumed,
    DerivedAtDisk,
    TooLate,
    LocalReply,
}

// Executable fixture. The first consumer keeps its own record, even if
// someone later stops the derived work. No layout bytes are read or written.
fn issue(policy: &[Point], req: Request) -> Vec<Event> {
    let mut log = Vec::new();
    let visit = |site: Point| policy.contains(&site) && denies(site, req);
    if matches!(req.origin, NewName | Interface) && (visit(Open) || visit(NoRaw)) {
        return vec![Event::OpenDenied];
    }
    let first = match req.object.door {
        Whole => DiskHead,
        Partition => ChildHead,
        Volume => VolumeHead,
    };
    if visit(first) {
        return vec![Event::ControlDenied, Event::LocalReply];
    }
    log.push(Event::Consumed);
    if DISK.contains(&req.control) || CHILD.contains(&req.control) {
        log.push(Event::DerivedAtDisk);
        if visit(AfterTranslation) {
            log.push(Event::TooLate);
        }
    }
    log
}

// An open decision cannot inspect the future IOCTL. In this experiment
// the raw open is refused unless known read-only. A duplicate has no
// second open. The control decision uses the bound object, never its name.
fn denies(site: Point, req: Request) -> bool {
    if req.object.subject == System {
        return false;
    }
    match site {
        Open => !matches!(req.access, Rights::Read),
        NoRaw => matches!(req.object.door, Whole | Partition),
        AfterTranslation => true, // deliberately late negative control
        DiskHead | ChildHead | VolumeHead => req.control != GET_LAYOUT,
    }
}

// Finite obligation set, not a discovery mechanism or a complete IOCTL
// classification. UPDATE refreshes mappings; it need not write the media.
const DISK: [u32; 5] = [GROW, 0x0007_c010, 0x0007_c054, 0x0007_c058, 0x0007_c100];
const CHILD: [u32; 2] = [0x0007_c008, SET_INFO_EX];
const GET_LAYOUT: u32 = 0x0007_0050;
const BASE_POINTS: [Point; 5] = [Open, DiskHead, ChildHead, VolumeHead, AfterTranslation];

fn obligations() -> impl Iterator<Item = Request> {
    [Hdd, Ssd].into_iter().flat_map(|subject| {
        [NewName, Interface, Held, Duplicate, Internal]
            .into_iter()
            .flat_map(move |origin| {
                DISK.into_iter()
                    .chain([UPDATE])
                    .map(|c| (Whole, c))
                    .chain(CHILD.into_iter().chain([UPDATE]).map(|c| (Partition, c)))
                    .chain([(Volume, SET_ATTRIBUTES)])
                    .map(move |(door, control)| {
                        let mut req = request(subject, door, origin, control);
                        if (control >> 14) & 3 == 0 {
                            req.access = Rights::Read;
                        }
                        req
                    })
            })
    })
}

#[derive(Clone, Copy)]
enum Reach {
    // Stipulated for this exact target and selector, never inferred from silence.
    Interposed(Object), // both the open and the relevant control if selected
    OpenOnly(Object),
    ControlOnly(Object),
    DirectToConsumer,
    ExcludedByConstruction,
    Unknown,
}

// The first candidate is a restriction on *new user opens*. The other
// candidates must be upstream of each specific consumer, not just the parent.
// Predict coverage independently of issue(), its event counters and denies().
fn covers(policy: &[Point], req: Request, reach: Reach) -> bool {
    if req.object.subject == System || req.control == GET_LAYOUT {
        return false;
    }
    let bound = match reach {
        Reach::ExcludedByConstruction => return true,
        Reach::Interposed(o) | Reach::OpenOnly(o) | Reach::ControlOnly(o) => o,
        Reach::DirectToConsumer | Reach::Unknown => return false,
    };
    if bound != req.object {
        return false;
    }
    let caught_at_open = !matches!(reach, Reach::ControlOnly(_))
        && matches!(req.origin, NewName | Interface)
        && ((policy.contains(&Open) && (req.control >> 14) & 2 != 0)
            || (policy.contains(&NoRaw) && req.object.door != Volume));
    let at_destination = match req.object.door {
        Whole => DiskHead,
        Partition => ChildHead,
        Volume => VolumeHead,
    };
    caught_at_open || (!matches!(reach, Reach::OpenOnly(_)) && policy.contains(&at_destination))
}

#[derive(Clone, Copy)]
enum Outstanding {
    Settled,
    OldControl,
    RevertOnClose,
    Unknown,
}

fn one_partition(bound: Object, affected: Option<&[Object]>) -> bool {
    // The proposed first configuration has one data partition on each medium.
    affected == Some(std::slice::from_ref(&bound))
}

// Both media also require independent evidence for entrances outside the
// catalog. A pending old effect cannot be intercepted by guarding a new IRP.
fn qualifies(
    policy: &[Point],
    paths: impl Fn(Request) -> Reach,
    other_routes: [Reach; 2],
    prior: Outstanding,
    affected: [Option<&[Object]>; 2],
) -> bool {
    matches!(prior, Outstanding::Settled)
        && other_routes
            .into_iter()
            .all(|r| matches!(r, Reach::ExcludedByConstruction))
        && obligations().all(|r| {
            let reach = paths(r);
            let index = usize::from(r.object.subject == Ssd);
            covers(policy, r, reach)
                && (r.control != SET_ATTRIBUTES
                    || matches!(reach, Reach::ExcludedByConstruction)
                    || one_partition(r.object, affected[index]))
        })
}

#[test]
fn the_opened_object_selects_the_target_before_the_first_consumer() {
    use Event::*;
    let policy = [DiskHead, ChildHead, VolumeHead];
    // Project the same replacement ID in SET_PARTITION_INFORMATION_EX.
    // A selector using the proposed ID alone must answer identically.
    let mut answers = std::collections::BTreeMap::new();
    for subject in [Hdd, Ssd, System] {
        for origin in [NewName, Interface, Held, Duplicate, Internal] {
            let r = request(subject, Partition, origin, SET_INFO_EX);
            let expected = if subject == System {
                vec![Consumed, DerivedAtDisk]
            } else {
                vec![ControlDenied, LocalReply]
            };
            let actual = issue(&policy, r);
            assert_eq!(actual, expected, "{r:?}");
            let observed = answers
                .entry((r.control, r.new_partition_id.unwrap()))
                .or_insert((false, false));
            observed.0 |= actual.contains(&ControlDenied);
            observed.1 |= actual.contains(&Consumed);
        }
    }
    assert_eq!(answers.len(), 1);
    assert_eq!(answers.values().next(), Some(&(true, true)));
}

#[test]
fn every_minimal_combination_meets_the_first_consumer_in_the_fixture() {
    let mut minimum = Vec::new();
    for bits in 0..1 << BASE_POINTS.len() {
        let policy: Vec<_> = BASE_POINTS
            .into_iter()
            .enumerate()
            .filter_map(|(i, site)| (bits & (1 << i) != 0).then_some(site))
            .collect();
        let mut all = true;
        let mut count = 0;
        for r in obligations() {
            let observations = issue(&policy, r);
            let blocked = matches!(
                observations.as_slice(),
                [Event::OpenDenied] | [Event::ControlDenied, Event::LocalReply]
            );
            assert_eq!(
                covers(&policy, r, Reach::Interposed(r.object)),
                blocked,
                "{policy:?} {r:?} {observations:?}"
            );
            all &= blocked;
            count += 1;
        }
        assert_eq!(count, 100);
        // Smaller masks were visited first. Each prior solution must
        // require at least one site outside this mask.
        if all && minimum.iter().all(|&m| m & !bits != 0) {
            minimum.push(bits);
        }
    }
    assert_eq!(minimum, [0b01110]); // disk + partition + volume
}

#[test]
fn an_open_cut_is_useful_only_for_covered_new_writable_opens() {
    use Event::*;
    for control in DISK.into_iter().chain(CHILD) {
        assert_eq!((control >> 14) & 3, 3);
        let door = if CHILD.contains(&control) {
            Partition
        } else {
            Whole
        };
        for origin in [NewName, Interface] {
            let r = request(Hdd, door, origin, control);
            assert!(covers(&[Open], r, Reach::Interposed(r.object)));
            for access in [Rights::ReadWrite, Rights::Write, Rights::Unresolved] {
                assert_eq!(issue(&[Open], Request { access, ..r }), [OpenDenied]);
            }
        }
        for origin in [Held, Duplicate, Internal] {
            let r = request(Hdd, door, origin, control);
            assert_eq!(
                issue(&[Open, AfterTranslation], r),
                [Consumed, DerivedAtDisk, TooLate]
            );
        }
    }
    for (door, control) in [
        (Whole, UPDATE),
        (Partition, UPDATE),
        (Volume, SET_ATTRIBUTES),
    ] {
        assert_eq!((control >> 14) & 3, 0);
        let mut r = request(Ssd, door, Interface, control);
        r.access = Rights::Read;
        assert_eq!(issue(&[Open, AfterTranslation], r), [Consumed]);
    }
    let q = request(Hdd, Whole, NewName, GET_LAYOUT);
    assert_eq!(issue(&[Open], q), [OpenDenied]); // collateral denial even for a query
    assert_eq!(issue(&[DiskHead], q), [Consumed]);
}

#[test]
fn a_parent_only_cut_or_one_unaccounted_entrance_disqualifies_the_set() {
    use Reach::*;
    let policy = [DiskHead, ChildHead, VolumeHead];
    let bound = |r: Request| Interposed(r.object);
    let none = [ExcludedByConstruction; 2];
    let ready = Outstanding::Settled;
    let (a, b) = (
        request(Hdd, Volume, Held, SET_ATTRIBUTES),
        request(Ssd, Volume, Held, SET_ATTRIBUTES),
    );
    let affected: [Option<&[Object]>; 2] = [
        Some(std::slice::from_ref(&a.object)),
        Some(std::slice::from_ref(&b.object)),
    ];
    assert!(qualifies(&policy, bound, none, ready, affected));
    assert!(!qualifies(&[DiskHead], bound, none, ready, affected));
    for prior in [
        Outstanding::OldControl,
        Outstanding::RevertOnClose,
        Outstanding::Unknown,
    ] {
        assert!(!qualifies(&policy, bound, none, prior, affected));
    }
    for index in 0..2 {
        for hole in [Unknown, DirectToConsumer] {
            let mut side = none;
            side[index] = hole;
            assert!(!qualifies(&policy, bound, side, ready, affected));
        }
    }
    for (i, r) in obligations().enumerate() {
        let another = if r.object.subject == Hdd { Ssd } else { Hdd };
        for gap in [
            Unknown,
            DirectToConsumer,
            Interposed(Object {
                subject: another,
                ..r.object
            }),
            Interposed(Object {
                generation: 6,
                ..r.object
            }),
        ] {
            let changed = |x: Request| {
                if x.object == r.object && x.origin == r.origin && x.control == r.control {
                    gap
                } else {
                    bound(x)
                }
            };
            assert!(
                !qualifies(&policy, changed, none, ready, affected),
                "uncovered entry {i}"
            );
        }
    }
}

#[test]
fn open_and_control_are_separate_routes_even_on_one_bound_object() {
    use Reach::*;
    let q = request(Hdd, Whole, Interface, GROW);
    assert!(covers(&[Open], q, OpenOnly(q.object)));
    assert!(!covers(&[DiskHead], q, OpenOnly(q.object)));
    assert!(!covers(&[Open], q, ControlOnly(q.object)));
    assert!(covers(&[DiskHead], q, ControlOnly(q.object)));
    // Existing rights can invalidate an otherwise useful early-open gate.
    let old = Request { origin: Held, ..q };
    assert!(!covers(&[Open, DiskHead], old, OpenOnly(old.object)));
    // SET_PARTITION_INFO can finish on the child with no original control
    // delivered to the parent. A later lower denial cannot repair the order.
    let child = request(Hdd, Partition, Duplicate, SET_INFO_EX);
    assert_eq!(
        issue(&[DiskHead, AfterTranslation], child),
        [Event::Consumed, Event::DerivedAtDisk, Event::TooLate]
    );
}

#[derive(Clone, Copy)]
struct View {
    backing: Object,
    start: u64,
    length: u64,
    capacity: u64,
    sector: u64,
}
impl View {
    // The synthetic binding has already fixed one ordinary data partition.
    // Mapping alone proves neither exclusive access nor NTFS ownership.
    fn map(
        self,
        target: Object,
        offset: u64,
        length: u64,
    ) -> Option<cache_types::range::ByteRange> {
        use cache_types::range::checked_range;
        if target != self.backing
            || target.subject != Hdd
            || target.door != Partition
            || self.start == 0
            || length == 0
            || self.capacity > i64::MAX as u64
            || !matches!(self.sector, 512 | 4096)
            || [self.capacity, self.start, self.length, offset, length]
                .iter()
                .any(|v| !v.is_multiple_of(self.sector))
        {
            return None;
        }
        let extent = checked_range(self.start, self.length, self.capacity).ok()?;
        checked_range(offset, length, self.length).ok()?;
        checked_range(extent.start.checked_add(offset)?, length, extent.end).ok()
    }
}

// A presentation-layer experiment. The backing store is never exposed as
// a disk by this fixture. A separate existing handle still defeats the view
// unless the backing authority actually fences that handle before admission.
#[test]
fn a_fixed_view_cannot_grant_growth_or_authority_over_the_original() {
    use cache_types::range::ByteRange;
    const MIB: u64 = 1 << 20;
    let object = request(Hdd, Partition, Held, SET_INFO_EX).object;
    let view = View {
        backing: object,
        start: MIB,
        length: 32 * MIB,
        capacity: 64 * MIB,
        sector: 4096,
    };
    assert_eq!(
        view.map(object, 0, 4096),
        Some(ByteRange {
            start: MIB,
            end: MIB + 4096
        })
    );
    assert_eq!(
        view.map(object, 32 * MIB - 4096, 4096),
        Some(ByteRange {
            start: 33 * MIB - 4096,
            end: 33 * MIB
        })
    );
    // Spare space on the disk does not belong to the exported partition.
    for (start, bytes) in [
        (32 * MIB, 4096),
        (32 * MIB - 4096, 8192),
        (0, 0),
        (512, 4096),
        (0, 512),
        (u64::MAX - 4095, 4096),
        (0, u64::MAX),
    ] {
        assert_eq!(view.map(object, start, bytes), None);
    }
    for stale in [
        Object {
            instance: 2,
            ..object
        },
        Object {
            generation: 6,
            ..object
        },
        Object {
            subject: Ssd,
            ..object
        },
    ] {
        assert_eq!(view.map(stale, 0, 4096), None);
    }
    for wrong in [
        View {
            capacity: 32 * MIB,
            ..view
        },
        View {
            start: u64::MAX - 4095,
            ..view
        },
        View { sector: 0, ..view },
        View { start: 0, ..view },
    ] {
        assert_eq!(wrong.map(object, 0, 4096), None);
    }
    let front = request(Hdd, Volume, Interface, GROW);
    assert_eq!(
        issue(&[VolumeHead], front),
        [Event::ControlDenied, Event::LocalReply]
    );
    let old = request(Hdd, Whole, Held, GROW);
    assert_eq!(
        issue(&[VolumeHead], old),
        [Event::Consumed, Event::DerivedAtDisk]
    );
    assert!(!covers(&[VolumeHead], old, Reach::DirectToConsumer));
}

#[test]
fn a_record_for_a_sibling_or_for_one_of_several_affected_volumes_is_insufficient() {
    for subject in [Hdd, Ssd] {
        let r = request(subject, Volume, Held, SET_ATTRIBUTES);
        let sibling = Object {
            instance: 9,
            ..r.object
        };
        let single = [r.object];
        let both = [r.object, sibling];
        let stale = [Object {
            generation: 6,
            ..r.object
        }];
        assert!(!covers(&[VolumeHead], r, Reach::ControlOnly(sibling)));
        for inventory in [None, Some(&[][..]), Some(&both[..]), Some(&stale[..])] {
            let mut scope: [Option<&[Object]>; 2] = [None, None];
            let h = request(Hdd, Volume, Held, SET_ATTRIBUTES);
            let c = request(Ssd, Volume, Held, SET_ATTRIBUTES);
            scope[0] = Some(std::slice::from_ref(&h.object));
            scope[1] = Some(std::slice::from_ref(&c.object));
            scope[usize::from(subject == Ssd)] = inventory;
            assert!(!qualifies(
                &BASE_POINTS,
                |x| Reach::Interposed(x.object),
                [Reach::ExcludedByConstruction; 2],
                Outstanding::Settled,
                scope
            ));
        }
        assert!(one_partition(r.object, Some(&single)));
        let unrelated = request(System, Partition, Held, SET_INFO_EX);
        let query = request(subject, Whole, Held, GET_LAYOUT);
        for q in [unrelated, query] {
            assert!(!covers(&BASE_POINTS, q, Reach::Interposed(q.object)));
        }
    }
}
