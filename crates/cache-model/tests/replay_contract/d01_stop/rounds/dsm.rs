//! #116. Test-only parsing and decision boundary for one public DSM subset.
//! No Windows API, P04 modification, kernel buffer or actual transfer.
use cache_types::range::{ByteRange, checked_range};

mod owner;

const MANAGE: u32 = 0x002d_9404;
const TRIM: u32 = 1;
const ENTIRE: u32 = 1;
const NO_FILE: u32 = 0x8000_0000;
const BYPASS_RZAT: u32 = 0x4000_0000;
const OFFLOAD_READ: u32 = 0x8000_0003;
const OFFLOAD_WRITE: u32 = 4;
const MIB: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coordinates {
    Disk,
    Partition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Binding {
    // Opaque fixture identities, not disk/partition numbers or addresses.
    owner: u8,
    partition: u8,
    generation: u8,
    coordinates: Coordinates,
    capacity: u64,
    data: ByteRange,
    logical: u64,
}

#[derive(Debug, Clone, Copy)]
struct Incoming<'a> {
    // The comparison presupposes a separately verified origin binding.
    bound: Option<Binding>,
    target: Binding,
    public: bool,
    code: u32,
    buffer: Option<&'a [u8]>,
    input_bytes: u32,
    before_effect: bool,
    below_dispatch: bool,
    can_refuse: bool,
}

#[derive(Debug, Eq, PartialEq)]
enum Reason {
    Envelope,
    Header,
    Action,
    OffloadWrite,
    UnsupportedRead,
    Flags,
    EntireSet,
    Table,
    Sector,
    Capacity,
    Outside,
    Changed,
    NoAuthority,
}

#[derive(Debug, Eq, PartialEq)]
enum Block {
    Exclude,
    Refuse(Reason),
}
use Block::*;
use Reason::*;

#[derive(Debug, Eq, PartialEq)]
struct Checked<'a> {
    target: Binding,
    input: &'a [u8],
}

fn sample(bytes: &[u8]) -> Incoming<'_> {
    let target = Binding {
        owner: 7,
        partition: 2,
        generation: 1,
        coordinates: Coordinates::Disk,
        capacity: 64 * MIB,
        data: ByteRange {
            start: MIB,
            end: 63 * MIB,
        },
        logical: 512,
    };
    Incoming {
        bound: Some(target),
        target,
        public: true,
        code: MANAGE,
        buffer: Some(bytes),
        input_bytes: bytes.len().try_into().unwrap(),
        before_effect: true,
        below_dispatch: true,
        can_refuse: true,
    }
}

fn list(entries: &[(i64, u64)]) -> Vec<u8> {
    let mut b = vec![0; 32];
    field(&mut b, 0, 28);
    field(&mut b, 4, TRIM);
    field(&mut b, 20, 32);
    field(&mut b, 24, (entries.len() * 16).try_into().unwrap());
    for (offset, length) in entries {
        b.extend(offset.to_le_bytes());
        b.extend(length.to_le_bytes());
    }
    b
}

fn field(bytes: &mut [u8], index: usize, value: u32) {
    bytes[index..index + 4].copy_from_slice(&value.to_le_bytes());
}

impl Binding {
    fn consistent(self) -> bool {
        self.owner != 0
            && self.partition != 0
            && self.generation != 0
            && matches!(self.logical, 512 | 4096)
            && self.capacity <= i64::MAX as u64
            && self.data.start != 0
            && self.data.start < self.data.end
            && self.data.end <= self.capacity
            && [self.data.start, self.data.end, self.capacity]
                .iter()
                .all(|x| x.is_multiple_of(self.logical))
    }

    fn absolute(self, offset: i64, len: u64) -> Result<ByteRange, Block> {
        if !self.consistent() {
            return Err(Exclude);
        }
        let pos = u64::try_from(offset).map_err(|_| Refuse(Capacity))?;
        if len == 0 || !pos.is_multiple_of(self.logical) || !len.is_multiple_of(self.logical) {
            return Err(Refuse(Sector));
        }
        let start = match self.coordinates {
            Coordinates::Disk => pos,
            Coordinates::Partition => {
                checked_range(pos, len, self.data.end - self.data.start)
                    .map_err(|_| Refuse(Outside))?;
                self.data.start.checked_add(pos).ok_or(Refuse(Capacity))?
            }
        };
        let bytes = checked_range(start, len, self.capacity).map_err(|_| Refuse(Capacity))?;
        if bytes.start < self.data.start || bytes.end > self.data.end {
            return Err(Refuse(Outside));
        }
        Ok(bytes)
    }
}

fn inspect(req: Incoming<'_>) -> Result<Checked<'_>, Block> {
    if req.bound != Some(req.target)
        || !req.target.consistent()
        || !req.before_effect
        || !req.below_dispatch
        || !req.can_refuse
    {
        return Err(Exclude);
    }
    if !req.public || req.code != MANAGE {
        return Err(Refuse(Envelope));
    }
    let input = req
        .buffer
        .and_then(|b| b.get(..req.input_bytes as usize))
        .ok_or(Refuse(Envelope))?;
    let h = input.first_chunk::<28>().ok_or(Refuse(Header))?;
    let u32_at = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap());
    if u32_at(0) != 28 {
        return Err(Refuse(Header));
    }
    // Do not mask the action, interpret its top bit as a Trim flag, or
    // share the Trim decoder with ODX parameters.
    match u32_at(4) {
        TRIM => (),
        OFFLOAD_WRITE => return Err(Refuse(OffloadWrite)),
        OFFLOAD_READ => return Err(Refuse(UnsupportedRead)),
        _ => return Err(Refuse(Action)),
    }
    if u32_at(12) != 0 || u32_at(16) != 0 {
        return Err(Refuse(Header));
    }
    let start = u32_at(20) as usize;
    let bytes = u32_at(24) as usize;
    match u32_at(8) {
        0 => (),
        ENTIRE if (start, bytes) == (0, 0) => return Err(Refuse(EntireSet)),
        ENTIRE => return Err(Refuse(Table)),
        _ => return Err(Refuse(Flags)),
    }
    if start < 28 || !start.is_multiple_of(8) || bytes == 0 || !bytes.is_multiple_of(16) {
        return Err(Refuse(Table));
    }
    let table = input
        .get(start..)
        .and_then(|b| b.get(..bytes))
        .ok_or(Refuse(Table))?;
    // No per-entry authorization or side effects. Every member must pass.
    for pair in table.as_chunks::<16>().0 {
        let offset = i64::from_le_bytes(pair[..8].try_into().unwrap());
        let len = u64::from_le_bytes(pair[8..].try_into().unwrap());
        req.target.absolute(offset, len)?;
    }
    Ok(Checked {
        target: req.target,
        input,
    })
}

#[derive(Clone, Copy)]
enum Forwarding {
    Unresolved,
    AssumedForOrderTest,
}

// A comparison on borrowed bytes, not a kernel lifetime or copying scheme.
// The stamp and original input are retained until the final decision.
impl Checked<'_> {
    fn recheck(&self, now: Incoming<'_>, rule: Forwarding) -> Result<(), Block> {
        let verified = inspect(now)?;
        if *self != verified {
            return Err(Refuse(Changed));
        }
        match rule {
            Forwarding::Unresolved => Err(Refuse(NoAuthority)),
            Forwarding::AssumedForOrderTest => Ok(()),
        }
    }
}

#[test]
fn a_structural_check_cannot_decide_the_whole_list() {
    let a = (2_097_152, 4096);
    for (entries, why) in [
        (vec![a, (67_108_864, 4096)], Capacity),
        (vec![(0, 4096), a], Outside),
        (vec![a, (67_104_768, 4096), a], Outside),
        (vec![a, (-512, 4096)], Capacity),
        (vec![a, (4_194_304, 0)], Sector),
        (vec![a, (4_194_304, 513)], Sector),
        (vec![a, (4_194_304, u64::MAX - 511)], Capacity),
    ] {
        let bytes = list(&entries);
        assert_eq!(
            inspect(sample(&bytes)).unwrap_err(),
            Refuse(why),
            "{entries:?}"
        );
    }
}

// Same synthetic byte layouts and declared lengths as dsm_trim_sdk.c.
// SDK acceptance, domain membership and a grant to forward are distinct.
#[test]
fn the_thirteen_sdk_shapes_receive_a_separate_target_decision() {
    let a = (2_097_152, 4096);
    let off = (67_108_864, 4096);
    let cases = [
        ("data", 0, 48, vec![a], None),
        ("disk-start", 0, 48, vec![(0, 4096)], Some(Outside)),
        ("512-only", 0, 48, vec![(2_097_664, 4096)], None),
        ("last-block", 0, 48, vec![(67_104_768, 4096)], Some(Outside)),
        ("past-end", 0, 48, vec![off], Some(Capacity)),
        ("two-data", 0, 64, vec![a, (4_194_304, 4096)], None),
        ("second-at-end", 0, 64, vec![a, off], Some(Capacity)),
        ("no-file", NO_FILE, 48, vec![a], Some(Flags)),
        ("bypass-rzat", BYPASS_RZAT, 48, vec![a], Some(Flags)),
        ("whole", ENTIRE, 28, vec![], Some(EntireSet)),
        ("whole-list", ENTIRE, 48, vec![a], Some(Table)),
        ("no-range", 0, 28, vec![], Some(Table)),
        ("short-table", 0, 47, vec![a], Some(Table)),
    ];
    for (name, flags, declared, entries, expected) in cases {
        let mut bytes = list(&entries);
        if entries.is_empty() {
            field(&mut bytes, 20, 0);
        }
        field(&mut bytes, 8, flags);
        bytes.resize(64, 0);
        let req = Incoming {
            input_bytes: declared,
            ..sample(&bytes)
        };
        let result = inspect(req);
        assert_eq!(
            result.as_ref().err(),
            expected.map(Refuse).as_ref(),
            "{name}"
        );
        if let Ok(candidate) = result {
            assert_eq!(
                candidate.recheck(req, Forwarding::Unresolved),
                Err(Refuse(NoAuthority))
            );
        }
    }
}

#[test]
fn destination_coordinates_and_exact_bounds_are_not_interchangeable() {
    let bytes = list(&[(0, 4096)]);
    let disk = sample(&bytes).target;
    let partition = Binding {
        coordinates: Coordinates::Partition,
        ..disk
    };
    assert_eq!(disk.absolute(0, 4096), Err(Refuse(Outside)));
    assert_eq!(partition.absolute(0, 4096), disk.absolute(MIB as i64, 4096));
    assert_eq!(partition.absolute(0, 4096).unwrap().start, MIB);
    assert_eq!(
        partition
            .absolute((62 * MIB - 4096) as i64, 4096)
            .unwrap()
            .end,
        63 * MIB
    );
    assert_eq!(
        partition.absolute((62 * MIB) as i64, 512),
        Err(Refuse(Outside))
    );
    assert_eq!(
        disk.absolute((63 * MIB - 512) as i64, 1024),
        Err(Refuse(Outside))
    );
    assert_eq!(
        disk.absolute((64 * MIB - 512) as i64, 1024),
        Err(Refuse(Capacity))
    );
    assert!(disk.absolute(2_097_664, 4096).is_ok());
    assert_eq!(
        Binding {
            logical: 4096,
            ..disk
        }
        .absolute(2_097_664, 4096),
        Err(Refuse(Sector))
    );
    for invalid in [
        Binding { logical: 0, ..disk },
        Binding { logical: 3, ..disk },
        Binding {
            capacity: u64::MAX,
            ..disk
        },
        Binding {
            capacity: 2 * MIB,
            ..disk
        },
        Binding {
            data: ByteRange {
                start: MIB,
                end: MIB,
            },
            ..disk
        },
        Binding {
            data: ByteRange {
                start: MIB,
                end: MIB - 1,
            },
            ..disk
        },
        Binding {
            data: ByteRange {
                start: MIB + 1,
                end: 3 * MIB,
            },
            ..disk
        },
    ] {
        assert_eq!(invalid.absolute(0, 512), Err(Exclude));
    }
}

#[test]
fn truncation_aliasing_and_unsupported_inputs_cannot_supply_authority() {
    let b = list(&[(2_097_152, 4096), (4_194_304, 4096)]);
    let original = sample(&b);
    // Even if an output buffer happens to make all bytes addressable.
    for len in 0..64 {
        assert!(
            inspect(Incoming {
                input_bytes: len,
                ..original
            })
            .is_err()
        );
        assert!(
            inspect(Incoming {
                buffer: Some(&b[..len as usize]),
                ..original
            })
            .is_err()
        );
    }
    for r in [
        Incoming {
            code: MANAGE + 4,
            ..original
        },
        Incoming {
            public: false,
            ..original
        },
        Incoming {
            buffer: None,
            ..original
        },
        Incoming {
            input_bytes: u32::MAX,
            ..original
        },
    ] {
        assert_eq!(inspect(r), Err(Refuse(Envelope)));
    }
    for r in [
        Incoming {
            before_effect: false,
            ..original
        },
        Incoming {
            can_refuse: false,
            ..original
        },
        Incoming {
            below_dispatch: false,
            ..original
        },
        Incoming {
            bound: None,
            ..original
        },
        Incoming {
            target: Binding {
                owner: 9,
                ..original.target
            },
            ..original
        },
    ] {
        assert_eq!(inspect(r), Err(Exclude));
    }
    for (index, value, why) in [
        (0, 27, Header),
        (0, 32, Header),
        (12, 32, Header),
        (16, 1, Header),
        (4, OFFLOAD_READ, UnsupportedRead),
        (4, OFFLOAD_WRITE, OffloadWrite),
        (4, 0x8000_0001, Action),
        (4, 0x1234, Action),
        (8, 2, Flags),
        (8, ENTIRE | NO_FILE, Flags),
        (20, 0, Table),
        (20, 24, Table),
        (20, 28, Table),
        (20, 36, Table),
        (20, u32::MAX - 7, Table),
        (24, 15, Table),
        (24, 0xffff_fff0, Table),
    ] {
        let mut damaged = b.clone();
        field(&mut damaged, index, value);
        assert_eq!(
            inspect(sample(&damaged)),
            Err(Refuse(why)),
            "{index}:{value}"
        );
    }
}

#[test]
fn a_different_valid_list_or_binding_requires_a_new_decision() {
    let a = list(&[(2_097_152, 4096), (4_194_304, 4096)]);
    let b = list(&[(2_097_152, 4096), (5_242_880, 4096)]);
    let mut padding = a.clone();
    padding[31] = 1;
    let old = sample(&a);
    let disk = old.target;
    for updated in [sample(&b), sample(&padding)] {
        assert!(inspect(updated).is_ok());
        assert_eq!(
            inspect(old)
                .unwrap()
                .recheck(updated, Forwarding::AssumedForOrderTest),
            Err(Refuse(Changed))
        );
    }
    for target in [
        Binding {
            generation: 2,
            ..disk
        },
        Binding { owner: 4, ..disk },
        Binding {
            partition: 3,
            ..disk
        },
        Binding {
            logical: 4096,
            ..disk
        },
        Binding {
            capacity: 65 * MIB,
            ..disk
        },
        Binding {
            data: ByteRange {
                start: 2 * MIB,
                ..disk.data
            },
            ..disk
        },
        Binding {
            coordinates: Coordinates::Partition,
            ..disk
        },
    ] {
        let now = Incoming {
            target,
            bound: Some(target),
            ..old
        };
        assert!(inspect(now).is_ok());
        assert_eq!(
            inspect(old)
                .unwrap()
                .recheck(now, Forwarding::AssumedForOrderTest),
            Err(Refuse(Changed))
        );
    }
}

// One logical cut through #113. The only releasing arm *assumes* that
// another authority has qualified this destructive action for forwarding.
// There is no such finding for P04. A real IRP is never constructed here.
#[test]
fn a_list_does_not_override_forwarding_authority_or_the_stop_barrier() {
    use super::{
        Accepted, Applied, Cache, Cause, Claim, Cold, Flush, Flushed, Forward, Hit, Hold,
        Interrupt, Local, Lower, Reclaim, Reply, Stamp, Stop, Terminal, Wait, Write, Written, at,
        hit, run,
    };
    let before = list(&[(2_097_152, 4096)]);
    let other = list(&[(4_194_304, 4096)]);
    let initial = sample(&before);
    for (rule, live, expected) in [
        (Forwarding::Unresolved, initial, Err(Refuse(NoAuthority))),
        (
            Forwarding::AssumedForOrderTest,
            sample(&other),
            Err(Refuse(Changed)),
        ),
        (
            Forwarding::AssumedForOrderTest,
            Incoming {
                below_dispatch: false,
                ..initial
            },
            Err(Exclude),
        ),
        (Forwarding::AssumedForOrderTest, initial, Ok(())),
    ] {
        let mut calls = at(1, hit()).to_vec();
        let held = inspect(initial).unwrap();
        calls.extend(at(
            1,
            [Write(0), Write(1), Hold(0), Written(1), Written(0), Reclaim],
        ));
        // A validated list alone cannot release this outstanding READ.
        if matches!(rule, Forwarding::AssumedForOrderTest) {
            calls.extend(at(1, [Claim(0), Forward(0)]));
            assert_eq!(run(&calls).records.last().unwrap().1, Wait);
        }
        calls.extend(at(1, [Cache(Terminal(Hit(1))), Reclaim]));
        let decision = held.recheck(live, rule);
        assert_eq!(decision, expected);
        // All arms face the same attempts to acquire and use the transfer
        // right. An unqualified point cannot fabricate even a local reply.
        match decision {
            Err(Refuse(_)) => calls.push(Stamp(1, Interrupt(0, Cause::PolicyDenied))),
            Err(Exclude) => calls.push(Stamp(1, Stop(0))),
            Ok(()) => (),
        }
        calls.extend(at(1, [Claim(0), Forward(0), Forward(0)]));
        if decision.is_ok() {
            calls.push(Stamp(1, Lower(0, Applied)));
        }
        calls.extend(at(1, [Reply(0), Reply(0), Claim(0), Forward(0)]));
        if decision.is_ok() {
            calls.extend(at(1, [Flush(0), Flushed(0, Applied), Cold(true)]));
        }
        let log = run(&calls);
        assert_eq!(
            log.records
                .iter()
                .filter(|&&(s, e)| s == Stamp(1, Forward(0)) && e == Accepted)
                .count(),
            usize::from(expected.is_ok())
        );
        if expected.is_ok() {
            assert_eq!(log.records.last(), Some(&(Stamp(1, Cold(true)), Accepted)));
        } else {
            let refused = log
                .records
                .iter()
                .filter(|&&(stamp, e)| {
                    stamp == Stamp(1, Reply(0)) && e == Local(Cause::PolicyDenied)
                })
                .count();
            assert_eq!(refused, usize::from(matches!(expected, Err(Refuse(_)))));
            assert!(
                !log.records
                    .iter()
                    .any(|&(Stamp(_, c), e)| matches!(c, Cold(_) | Lower(..))
                        || (c == Claim(0) && e == Accepted))
            );
        }
    }
}

#[test]
fn a_larger_table_and_role_relative_endpoints_use_the_same_all_entries_rule() {
    let mut entries = vec![(2_097_152, 4096); 257];
    let good = list(&entries);
    assert!(good.len() > 4096);
    assert!(inspect(sample(&good)).is_ok());
    entries[256] = (67_108_864, 4096);
    assert_eq!(inspect(sample(&list(&entries))), Err(Refuse(Capacity)));
    // Use byte-domain set containment as an independent small geometry oracle.
    for logical in [512_u64, 4096] {
        for coordinates in [Coordinates::Disk, Coordinates::Partition] {
            let mut b = sample(&good).target;
            b.capacity = 8 * logical;
            b.data = ByteRange {
                start: logical * 2,
                end: logical * 6,
            };
            b.coordinates = coordinates;
            b.logical = logical;
            let base = if coordinates == Coordinates::Disk {
                0
            } else {
                logical * 2
            };
            for i in -1..=17i64 {
                for n in 0..=18 {
                    let offset = i * (logical as i64 / 2);
                    let bytes = n * (logical / 2);
                    let allowed = offset >= 0
                        && i % 2 == 0
                        && n > 0
                        && n % 2 == 0
                        && (0..n / 2)
                            .all(|k| (2..6).contains(&(base / logical + i as u64 / 2 + k)));
                    let raw = list(&[(offset, bytes)]);
                    let req = Incoming {
                        target: b,
                        bound: Some(b),
                        ..sample(&raw)
                    };
                    assert_eq!(inspect(req).is_ok(), allowed, "{b:?} start {i} len {n}");
                    if allowed {
                        assert_eq!(
                            b.absolute(offset, bytes),
                            Ok(ByteRange {
                                start: base + offset as u64,
                                end: base + offset as u64 + bytes
                            })
                        );
                    }
                }
            }
        }
    }
}

// One queue owner, one immutable input. A request delivered to this fixture
// cannot obtain a claim through the ordinary path. Re-evaluate on every
// attempt, including one after a previous wait. The host lock models the
// binding remaining stable at commitment, not a kernel buffer lifetime.
mod handoff {
    use super::super::{
        Accepted, Cause, Claim, Command, Effect, Fault, Forward, Hold, Interrupt, Machine, Stamp,
        Stop, Wait,
    };
    use super::{Block::*, Checked, Forwarding, Incoming, inspect};
    pub(super) struct Pending<'a> {
        machine: Machine,
        original: Checked<'a>,
        live: Incoming<'a>,
        rule: Forwarding,
        committed: bool,
        excluded: bool,
        stale_precheck: bool,
        observations: Vec<(Stamp, Effect)>,
    }

    impl<'a> Pending<'a> {
        pub(super) fn new(r: Incoming<'a>, rule: Forwarding, stale_precheck: bool) -> Self {
            let mut pending = Self {
                machine: Machine::new(Fault::None),
                original: inspect(r).unwrap(),
                live: r,
                rule,
                committed: false,
                excluded: false,
                stale_precheck,
                observations: Vec::new(),
            };
            assert_eq!(pending.apply(Hold(0)), Accepted);
            pending
        }

        fn apply(&mut self, cmd: Command) -> Effect {
            let mark = Stamp(self.original.target.generation, cmd);
            let got = self.machine.step(mark);
            self.observations.push((mark, got));
            got
        }

        pub(super) fn replace(&mut self, r: Incoming<'a>) -> bool {
            if self.committed || self.excluded {
                return false;
            }
            self.live = r;
            true
        }

        pub(super) fn ask(&mut self, cmd: Command) -> Effect {
            if cmd != Claim(0) || self.committed {
                return self.apply(cmd);
            }
            if self.excluded {
                return Wait;
            }
            if !self.stale_precheck {
                match self.original.recheck(self.live, self.rule) {
                    Ok(()) => (),
                    Err(Refuse(_)) => {
                        self.apply(Interrupt(0, Cause::PolicyDenied));
                        return Wait;
                    }
                    Err(Exclude) => {
                        self.excluded = true;
                        self.apply(Stop(0));
                        return Wait;
                    }
                }
            }
            let outcome = self.apply(cmd);
            self.committed = outcome == Accepted;
            outcome
        }

        pub(super) fn finish(mut self) -> Vec<(Stamp, Effect)> {
            self.ask(Forward(0));
            self.ask(Forward(0));
            self.observations
        }
    }
}

#[test]
fn a_competing_claim_cannot_turn_a_stale_approval_into_a_transfer() {
    use super::{
        Accepted, Cause, Claim, Forward, Local, Log, Reclaim, Reply, Stamp, Wait, Write, Written,
    };
    use std::sync::Mutex;
    let first = list(&[(2_097_152, 4096)]);
    let second = list(&[(2_101_248, 4096)]);
    let (initial, changed) = (sample(&first), sample(&second));
    let lost = Incoming {
        below_dispatch: false,
        ..initial
    };
    // Both spatial checks succeed. Only the original list was held.
    assert!(inspect(changed).is_ok());
    let hyp = Forwarding::AssumedForOrderTest;
    for (stale, rule, live, expected_sends, local) in [
        (false, hyp, changed, 0, 1),
        (false, hyp, lost, 0, 0),
        (false, Forwarding::Unresolved, initial, 0, 1),
        (false, hyp, initial, 1, 0),
        (true, hyp, changed, 1, 0), // stale decision: wrong transfer on the same schedule
    ] {
        let staged = Mutex::new(handoff::Pending::new(initial, rule, stale));
        {
            let mut q = staged.lock().unwrap();
            for c in [Write(0), Write(1), Written(1), Reclaim] {
                assert_eq!(q.ask(c), Accepted);
            }
            assert_eq!(q.ask(Claim(0)), Wait);
            assert!(q.replace(live));
            assert_eq!(q.ask(Written(0)), Accepted);
        }
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| staged.lock().unwrap().ask(Claim(0)));
            }
        });
        let mut q = staged.into_inner().unwrap();
        if expected_sends == 1 || !live.below_dispatch {
            assert!(!q.replace(changed));
        }
        q.ask(Reply(0));
        q.ask(Reply(0));
        let observed = q.finish();
        let mut audit = Log::default();
        for &(s, e) in &observed {
            audit.record(s, e).unwrap();
        }
        let count = |op, result| {
            observed
                .iter()
                .filter(|&&(s, e)| s == Stamp(1, op) && e == result)
                .count()
        };
        assert_eq!(count(Claim(0), Accepted), expected_sends);
        assert_eq!(count(Forward(0), Accepted), expected_sends);
        assert_eq!(count(Reply(0), Local(Cause::PolicyDenied)), local);
        // The queue's own history cannot know the bytes. Check the
        // externally offered version separately from the ordering oracle.
        let wrong_payload = live.buffer != initial.buffer && count(Forward(0), Accepted) > 0;
        assert_eq!(wrong_payload, stale);
    }
}
