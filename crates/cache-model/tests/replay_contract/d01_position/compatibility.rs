//! #112. Synthetic decisions only. No file handles, commands or allowlist
//! from this integration test are used by the driver or any product path.
use super::{GET_LAYOUT, GROW, UPDATE};
use Access::*;
use Boundary::*;
use Disposition::*;

const LENGTH: u32 = 0x0007_405c;
const RESET: u32 = 0x002d_5004;
const QUERY_PROPERTY: u32 = 0x002d_1400;
const PREDICT: u32 = 0x002d_1100;
const PREDICTION_CONFIG: u32 = 0x002d_1104;
const SCSI_PASS: u32 = 0x0004_d004;
const ATA_PASS: u32 = 0x0004_d02c;

// Project the two FILE_*_DATA bits of *effective* access for these examples.
// Metadata denotes absence of both bits, not a non-mutating capability.
// Not dwDesiredAccess and not a proof of grant or of target support.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Access {
    Metadata = 0,
    Read = 1,
    Write = 2,
    Both = 3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Disposition {
    QueryCandidate,
    AdapterLog,
    DeviceLog,
    Maintenance,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Boundary {
    InspectRequests,
    RejectWritable,
    MetadataOnly,
    RejectAllRaw,
    StayOff,
}

fn config(set: u8) -> [u8; 12] {
    let mut b = [0; 12];
    b[0] = 1;
    b[4] = 12;
    b[8] = set;
    b
}

#[test]
fn equal_create_and_equal_code_can_still_need_opposite_treatment() {
    // Neither the name nor the desired access can encode a future request.
    let inputs = [config(0), config(1)];
    assert_eq!((PREDICTION_CONFIG >> 14) & 3, 0);
    for (input, decision) in inputs.iter().zip([QueryCandidate, Maintenance]) {
        assert_eq!(
            classify(PREDICTION_CONFIG, input),
            decision,
            "Set={} with the same 12-byte envelope",
            input[8]
        );
    }
}

// Narrow *examples* with externally established semantics. Nothing is
// forwarded. An unsupported request needs safe refusal or exclusion too.
fn classify(code: u32, input: &[u8]) -> Disposition {
    match code {
        GET_LAYOUT | LENGTH | PREDICT if input.is_empty() => QueryCandidate,
        // Only a plain StorageDeviceProperty/PropertyStandardQuery sample.
        // A vendor or protocol payload must not inherit that decision.
        QUERY_PROPERTY if input == [0; 12] => QueryCandidate,
        // Only the two canonical, zero-initialized sample buffers. This is
        // shape recognition. Neither shape grants access to a command.
        QUERY_PROPERTY if matches!(input.len(), 560 | 4144) => {
            let word = |i: usize| u32::from_le_bytes(input[i..i + 4].try_into().unwrap());
            if word(4) != 0
                || word(8) != 3
                || word(12) != 2
                || word(16) != 2
                || word(20) != 0
                || word(24) != 40
                || input[32..].iter().any(|&n| n != 0)
            {
                return Unsupported;
            }
            match (word(0), word(28), input.len() - 48) {
                (49, 4096, 4096) => AdapterLog,
                (50, 512, 512) => DeviceLog,
                _ => Unsupported,
            }
        }
        PREDICTION_CONFIG if input == config(0) => QueryCandidate,
        PREDICTION_CONFIG if input == config(1) => Maintenance,
        UPDATE | RESET | GROW => Maintenance,
        _ => Unsupported,
    }
}

const PROFILES: [Boundary; 4] = [InspectRequests, RejectWritable, MetadataOnly, RejectAllRaw];
const RIGHTS: [Access; 4] = [Metadata, Read, Write, Both];

fn raw_open(policy: Boundary, ceiling: Access) -> bool {
    match policy {
        InspectRequests => true,
        RejectWritable => matches!(ceiling, Metadata | Read),
        MetadataOnly => ceiling == Metadata,
        RejectAllRaw | StayOff => false,
    }
}

// Facts supplied by a hypothetical qualification. A true bit covers the
// *whole* corresponding capability class, including safe refusal of unknown
// controls. No classification is obtained from a process name or timestamp.
#[derive(Clone, Copy)]
struct Facts {
    ordinary_and_mount_preserved: bool,
    other_routes_closed: bool, // both media, already-open users, kernel, volume and alternate destinations
    direct_open_cut: bool,
    ceiling_proven: bool,           // also through duplication/privilege changes
    before_first_effect: [bool; 4], // minimum effective rights: any, R, W, R+W
}

fn choose(f: Facts, essential_raw: &[Access]) -> Boundary {
    choose_with(f, |candidate| {
        essential_raw.iter().all(|&g| raw_open(candidate, g))
    })
}

fn choose_with(f: Facts, preserves: impl Fn(Boundary) -> bool) -> Boundary {
    common(&[f], preserves)
}

// Externally fixed alias set, with a complete proof per entrance. A
// capability issued at one entrance must not gain rights through another.
fn common(aliases: &[Facts], preserves: impl Fn(Boundary) -> bool) -> Boundary {
    if aliases.is_empty()
        || aliases
            .iter()
            .any(|f| !f.ordinary_and_mount_preserved || !f.other_routes_closed)
    {
        return StayOff;
    }
    let supports = |f: &Facts, candidate: Boundary| {
        let [any, read, write, both] = f.before_first_effect;
        match candidate {
            InspectRequests => any && read && write && both,
            RejectWritable => f.direct_open_cut && f.ceiling_proven && any && read,
            MetadataOnly => f.direct_open_cut && f.ceiling_proven && any,
            RejectAllRaw => f.direct_open_cut,
            StayOff => false,
        }
    };
    PROFILES
        .into_iter()
        .find(|&b| preserves(b) && aliases.iter().all(|f| supports(f, b)))
        .unwrap_or(StayOff)
}

fn exposed(rights: Access, required: Access) -> bool {
    rights as u8 & required as u8 == required as u8
}

fn bits(code: u32) -> Access {
    RIGHTS[((code >> 14) & 3) as usize]
}

#[test]
fn the_same_effective_access_can_reach_queries_and_maintenance_controls() {
    // A synthetically established ceiling is the same for each pair. No
    // oracle label, later command, or caller identity reaches raw_open().
    for (access, a, b) in [
        (Metadata, PREDICT, UPDATE),
        (Read, LENGTH, RESET),
        (Both, SCSI_PASS, GROW),
    ] {
        assert_eq!(bits(a), bits(b));
        assert_eq!(bits(a), access);
        assert!(exposed(access, bits(a)) && exposed(access, bits(b)));
        // Two continuations of this same opening cannot be separated by
        // either possible decision on that opening alone.
        for admit in [false, true] {
            let kept_query = admit && exposed(access, bits(a));
            let stopped_control = !admit || !exposed(access, bits(b));
            assert!(!kept_query || !stopped_control);
        }
    }
    // A read-only diagnostic purpose does not authorize the general pass-through.
    for pass in [SCSI_PASS, ATA_PASS] {
        assert_eq!(bits(pass), Both);
        assert_eq!(classify(pass, &[]), Unsupported);
    }
    for c in [UPDATE, RESET, GROW] {
        assert_eq!(classify(c, &[]), Maintenance);
    }
    for c in [GET_LAYOUT, LENGTH, PREDICT] {
        assert_eq!(classify(c, &[]), QueryCandidate);
    }
}

#[test]
fn protocol_and_configuration_unknowns_stay_outside_the_narrow_subset() {
    assert_eq!(bits(QUERY_PROPERTY), Metadata);
    assert_eq!(classify(QUERY_PROPERTY, &[0; 12]), QueryCandidate);
    let mut protocol = [0; 48];
    protocol[0] = 50; // StorageDeviceProtocolSpecificProperty
    for opaque in [protocol.as_slice(), &protocol[..12], &[0; 8], &[]] {
        assert_eq!(classify(QUERY_PROPERTY, opaque), Unsupported);
    }
    for index in 0..12 {
        let mut bad = config(0);
        bad[index] ^= 0x80;
        assert_eq!(classify(PREDICTION_CONFIG, &bad), Unsupported);
        assert_eq!(classify(PREDICTION_CONFIG, &bad[..index]), Unsupported);
    }
    assert_eq!(classify(0, &[]), Unsupported);
}

// Independent finite oracle: enumerate admitted grants and every compatible
// rights requirement instead of reusing the candidate's shortcut.
#[test]
fn keep_the_most_compatible_provable_profile_or_do_not_use_the_cache() {
    let profiles = [
        (InspectRequests, &RIGHTS[..]),
        (RejectWritable, &RIGHTS[..2]),
        (MetadataOnly, &RIGHTS[..1]),
        (RejectAllRaw, &[][..]),
    ];
    for (b, admitted) in profiles {
        for g in RIGHTS {
            assert_eq!(raw_open(b, g), admitted.contains(&g), "{b:?} {g:?}");
        }
    }
    for mask in 0..256 {
        let f = Facts {
            ordinary_and_mount_preserved: mask & 1 != 0,
            other_routes_closed: mask & 2 != 0,
            direct_open_cut: mask & 4 != 0,
            ceiling_proven: mask & 8 != 0,
            before_first_effect: std::array::from_fn(|i| mask & (16 << i) != 0),
        };
        for needs in 0..16 {
            let required: Vec<_> = RIGHTS
                .into_iter()
                .filter(|&g| needs & (1 << (g as u8)) != 0)
                .collect();
            let oracle = profiles
                .into_iter()
                .find(|(_, grants)| {
                    f.ordinary_and_mount_preserved
                        && f.other_routes_closed
                        && (grants.len() == 4 || f.direct_open_cut)
                        && (grants.is_empty() || grants.len() == 4 || f.ceiling_proven)
                        && required.iter().all(|k| grants.contains(k))
                        && grants.iter().all(|&g| {
                            RIGHTS
                                .into_iter()
                                .all(|a| !exposed(g, a) || f.before_first_effect[a as usize])
                        })
                })
                .map(|x| x.0)
                .unwrap_or(StayOff);
            let outcome = choose(f, &required);
            assert_eq!(outcome, oracle, "{mask} {required:?}");
        }
    }
}

#[test]
fn a_partial_restriction_must_not_break_a_required_application_path() {
    let f = Facts {
        ordinary_and_mount_preserved: true,
        other_routes_closed: true,
        direct_open_cut: true,
        ceiling_proven: true,
        before_first_effect: [true, true, false, false],
    };
    assert_eq!(choose(f, &[Read]), RejectWritable);
    // A required read/write open for a legitimate query cannot be sacrificed.
    assert_eq!(choose(f, &[Both]), StayOff);
    let reset_unknown = Facts {
        before_first_effect: [true, false, false, false],
        ..f
    };
    assert_eq!(choose(reset_unknown, &[]), MetadataOnly);
    assert_eq!(choose(reset_unknown, &[Read]), StayOff);
    let refresh_unknown = Facts {
        before_first_effect: [false, true, true, true],
        ..f
    };
    assert_eq!(choose(refresh_unknown, &[]), RejectAllRaw);
    assert_eq!(choose(refresh_unknown, &[Metadata]), StayOff);
    assert_eq!(
        choose(
            Facts {
                ordinary_and_mount_preserved: false,
                ..f
            },
            &[]
        ),
        StayOff
    );
}

// A single mandatory diagnostic with a possible second open. "Reached"
// means only that this test policy did not break it, not device success.
#[derive(Clone, Copy)]
struct Diagnostic<'a> {
    primary: Access,
    retry_zero_on_open_error: bool,
    code: u32,
    bytes: &'a [u8],
}

impl Diagnostic<'_> {
    fn preserved(self, filter: Boundary) -> bool {
        let grant = if raw_open(filter, self.primary) {
            self.primary
        } else if self.retry_zero_on_open_error && raw_open(filter, Metadata) {
            Metadata
        } else {
            return false;
        };
        // The control number is only a lower bound. The Win32 contract
        // for GET_DRIVE_LAYOUT_EX independently calls for read access.
        let minimum = match self.code {
            GET_LAYOUT => Read,
            _ => bits(self.code),
        };
        exposed(grant, minimum) && classify(self.code, self.bytes) == QueryCandidate
    }
}

#[test]
fn keeping_an_open_does_not_preserve_the_required_command() {
    let f = Facts {
        ordinary_and_mount_preserved: true,
        other_routes_closed: true,
        direct_open_cut: true,
        ceiling_proven: true,
        before_first_effect: [true; 4],
    };
    let descriptor = Diagnostic {
        primary: Both,
        retry_zero_on_open_error: true,
        code: QUERY_PROPERTY,
        bytes: &[0; 12],
    };
    let layout = Diagnostic {
        code: GET_LAYOUT,
        bytes: &[],
        ..descriptor
    };
    assert_eq!(bits(layout.code), Metadata);
    assert!(!layout.preserved(RejectWritable));
    assert!(layout.preserved(InspectRequests));
    let needs_read = Diagnostic {
        code: LENGTH,
        ..layout
    };
    let opaque = Diagnostic {
        code: ATA_PASS,
        ..layout
    };
    assert!(descriptor.preserved(RejectWritable));
    assert!(
        !Diagnostic {
            retry_zero_on_open_error: false,
            ..descriptor
        }
        .preserved(RejectWritable)
    );
    assert!(needs_read.preserved(InspectRequests));
    assert!(!needs_read.preserved(RejectWritable));
    assert!(!opaque.preserved(InspectRequests));
    assert!(!descriptor.preserved(RejectAllRaw));
    assert_eq!(choose_with(f, |b| descriptor.preserved(b)), InspectRequests);
    assert_eq!(choose_with(f, |b| opaque.preserved(b)), StayOff);
    let stop_at_create = Facts {
        before_first_effect: [true, true, false, false],
        ..f
    };
    assert_eq!(
        choose_with(stop_at_create, |b| descriptor.preserved(b)),
        RejectWritable
    );
    assert_eq!(
        choose_with(stop_at_create, |b| needs_read.preserved(b)),
        StayOff
    );
}

// Rebuild two observed source layouts, without opening either device.
// No device success, valid response, or lack of side effects is implied.
#[test]
fn a_shared_property_number_does_not_qualify_two_health_queries() {
    for (property, size, expected) in [(49u32, 4096u32, AdapterLog), (50, 512, DeviceLog)] {
        let mut bytes = vec![0; 48 + size as usize];
        let words = [property, 0, 3, 2, 2, 0, 40, size];
        for (dst, src) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            dst.copy_from_slice(&src.to_le_bytes());
        }
        assert_eq!(classify(QUERY_PROPERTY, &bytes), expected);
        let path = Diagnostic {
            primary: Both,
            retry_zero_on_open_error: property == 50,
            code: QUERY_PROPERTY,
            bytes: &bytes,
        };
        for policy in PROFILES {
            assert!(!path.preserved(policy));
        }
        for i in [0, 7, 8, 47, 48, bytes.len() - 1] {
            assert_eq!(classify(QUERY_PROPERTY, &bytes[..i]), Unsupported);
        }
        for i in (0..48).chain([48, bytes.len() - 1]) {
            bytes[i] ^= 1;
            assert_eq!(classify(QUERY_PROPERTY, &bytes), Unsupported);
            bytes[i] ^= 1;
        }
        bytes.push(0);
        assert_eq!(classify(QUERY_PROPERTY, &bytes), Unsupported);
    }
}

// One policy per interchangeable group of entrances. In this fixture the
// parent has two equivalent names and the child is independently mediated.
#[test]
fn losing_one_alias_cannot_be_hidden_and_a_separate_child_need_not_cost_parent_reads() {
    let r = Facts {
        ordinary_and_mount_preserved: true,
        other_routes_closed: true,
        direct_open_cut: true,
        ceiling_proven: true,
        before_first_effect: [true, true, false, false],
    };
    let all = Facts {
        before_first_effect: [true; 4],
        ..r
    };
    let unknown = Facts {
        before_first_effect: [false; 4],
        ..r
    };
    let open_bypasses = Facts {
        direct_open_cut: false,
        ..unknown
    };
    let needs_parent_read = |b| raw_open(b, Read);
    let optional = |_| true;
    use super::open_observation::{Route, fixture_routes, match_routes};
    let scope = super::Subject::Hdd;
    let [numbered, interface, child] = fixture_routes(scope);
    let combined = |rows: &[(Route, Facts)]| {
        let [one, two, partition] = match_routes(scope, rows)?;
        let a = common(&[one, two], needs_parent_read);
        let b = common(&[partition], optional);
        (a != StayOff && b != StayOff).then_some([a, b])
    };
    let a = (numbered, all);
    let b = (interface, r);
    let c = (child, unknown);
    assert_eq!(combined(&[a, b, c]), Some([RejectWritable, RejectAllRaw]));
    assert_eq!(
        combined(&[(numbered, r), (interface, all), c]),
        Some([RejectWritable, RejectAllRaw])
    );
    assert_eq!(combined(&[c, b, a]), Some([RejectWritable, RejectAllRaw]));
    assert_eq!(combined(&[a, (interface, unknown), (child, all)]), None);
    assert_eq!(combined(&[a, b, (child, open_bypasses)]), None);
    assert_eq!(combined(&[a, b]), None);
    assert_eq!(combined(&[a, (child, r)]), None);
    assert_eq!(combined(&[a, b, b, (child, r)]), None);
    assert_eq!(
        combined(&[
            a,
            b,
            (
                child,
                Facts {
                    ordinary_and_mount_preserved: false,
                    ..unknown
                }
            )
        ]),
        None
    );
    // Missing the second parent name or the partition cannot be repaired
    // by repeating another name, even with a plausible scope and count.
    assert_eq!(combined(&[(numbered, r), (numbered, all), c]), None);
    assert_eq!(
        combined(&[(numbered, r), (interface, all), (interface, unknown)]),
        None
    );
    // Disjoint certificates cannot be pieced together across aliases.
    let requests_only = Facts {
        direct_open_cut: false,
        ..all
    };
    assert_eq!(common(&[requests_only, r], optional), StayOff);
}
