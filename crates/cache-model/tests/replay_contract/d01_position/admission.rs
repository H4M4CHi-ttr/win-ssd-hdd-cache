//! #112: one admission window, not a PnP implementation. Test whether a
//! prerequisite at CREATE can protect a control consumed above that point.
//! A continuing lease on the full set of routes is an explicit premise.
use super::*;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Model {
    Normal,
    CountSuccess,
    ReleaseAtCleanup,
    ForgetOnRestart,
    ReleaseAtClose,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct File {
    target: Object,
    birth: u8, // unique in the window, shared by duplicate handles
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Prior {
    Opening,
    Issued,
    Closed,
    Settled,
}

struct Window {
    model: Model,
    continuous: bool,
    armed: bool,
    prior: Vec<(File, Prior)>,
}

fn file(name: Subject, door: Door, birth: u8) -> File {
    File {
        target: request(name, door, Interface, GROW).object,
        birth,
    }
}

impl Window {
    fn first(model: Model) -> Self {
        Self {
            model,
            continuous: true,
            armed: false,
            prior: Vec::new(),
        }
    }
    // The test drives each potentially writable CREATE once, then supplies
    // separate positive evidence of grant, close and effect settlement.
    fn reserve(&mut self, f: File) -> bool {
        if f.target.subject == System {
            return true;
        }
        if self.armed {
            return false;
        }
        if self.prior.iter().any(|(k, _)| *k == f) {
            self.continuous = false;
        }
        self.prior.push((f, Prior::Opening));
        true
    }
    fn granted(&mut self, f: File) {
        match self.prior.iter_mut().find(|(k, _)| *k == f) {
            Some((_, p @ Prior::Opening)) => *p = Prior::Issued,
            _ => self.continuous = false,
        }
    }
    fn cleanup(&mut self, f: File) {
        if self.model == Model::ReleaseAtCleanup {
            self.prior.retain(|(k, _)| *k != f);
        }
    }
    fn close(&mut self, f: File) {
        if let Some((_, p @ Prior::Issued)) = self.prior.iter_mut().find(|(k, _)| *k == f) {
            *p = Prior::Closed;
        }
    }
    fn settled(&mut self, f: File) {
        if let Some((_, p @ Prior::Closed)) = self.prior.iter_mut().find(|(k, _)| *k == f) {
            *p = Prior::Settled;
        }
    }
    fn restart(&mut self) {
        if self.model == Model::ForgetOnRestart {
            self.prior.clear();
        }
    }

    // A failed CREATE that already reached the lower path is not proof
    // that no independent work was produced. Retain that obligation.
    fn failed_after_issue(&mut self, f: File) {
        if let Some((_, p @ Prior::Opening)) = self.prior.iter_mut().find(|(k, _)| *k == f) {
            *p = Prior::Closed;
        }
    }

    fn rejected_before_issue(&mut self, f: File) {
        if let Some((_, p @ Prior::Opening)) = self.prior.iter_mut().find(|(k, _)| *k == f) {
            *p = Prior::Settled;
        }
    }

    fn eligible(&self) -> bool {
        self.continuous
            && self.armed
            && self.prior.iter().all(|&(_, phase)| match phase {
                Prior::Settled => true,
                Prior::Opening => self.model == Model::CountSuccess,
                Prior::Closed => self.model == Model::ReleaseAtClose,
                Prior::Issued => false,
            })
    }

    // All new WRITE-capable raw opens are fenced before the lower call.
    // Existing rights are absent only after the independent history proof.
    // This says nothing about callers that don't need such an open.
    fn covered(&self, gaps: Option<Gap>) -> bool {
        if !self.eligible() {
            return false;
        }
        let classify = |r: Request| {
            let write = (r.control >> 14) & 2 != 0;
            match r.origin {
                _ if !write && gaps == Some(Gap::AnyAccess) => Reach::Unknown,
                Internal if gaps == Some(Gap::Internal) => Reach::DirectToConsumer,
                Interface if gaps == Some(Gap::Alias) => Reach::Unknown,
                Held | Duplicate if gaps == Some(Gap::UntrackedGrant) => Reach::Unknown,
                // An independent veto is required for non-handle issuers
                // and controls without the WRITE prerequisite.
                Internal => Reach::ControlOnly(r.object),
                _ if !write => Reach::ControlOnly(r.object),
                NewName | Interface => Reach::OpenOnly(r.object),
                Held | Duplicate => Reach::ExcludedByConstruction,
            }
        };
        let h = request(Hdd, Volume, Held, SET_ATTRIBUTES).object;
        let s = request(Ssd, Volume, Held, SET_ATTRIBUTES).object;
        let mut other = [Reach::ExcludedByConstruction; 2];
        if gaps == Some(Gap::Adapter) {
            other[1] = Reach::Unknown;
        }
        qualifies(
            &[Open, DiskHead, ChildHead, VolumeHead],
            classify,
            other,
            Outstanding::Settled,
            [Some(&[h]), Some(&[s])],
        )
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Gap {
    AnyAccess,
    Internal,
    Alias,
    UntrackedGrant,
    Adapter,
}

#[test]
fn a_create_in_flight_must_already_count_before_the_last_admission_check() {
    let f = file(Hdd, Whole, 1);
    let mut w = Window::first(Model::Normal);
    assert!(w.reserve(f));
    w.armed = true;
    assert!(
        !w.eligible(),
        "not granted yet does not mean unable to issue"
    );
    w.granted(f);
    w.cleanup(f);
    assert!(!w.eligible());
    w.close(f);
    assert!(
        !w.eligible(),
        "a separate lower effect may still be outstanding"
    );
    w.settled(f);
    assert!(w.eligible());
}

#[test]
fn closing_one_file_or_restarting_does_not_erase_other_authorities() {
    let mut w = Window::first(Model::Normal);
    let a = file(Hdd, Whole, 1);
    let duplicate = a; // no second CREATE for a duplicate of that object
    let b = file(Hdd, Whole, 2);
    let c = file(Ssd, Partition, 1);
    for f in [a, b, c] {
        assert!(w.reserve(f));
    }
    w.granted(a);
    w.granted(c);
    w.armed = true;
    assert!(!w.reserve(file(Hdd, Partition, 5)));
    assert!(!w.reserve(file(Ssd, Whole, 7)));
    assert!(w.reserve(file(System, Whole, 8)));
    w.rejected_before_issue(b);
    w.cleanup(duplicate);
    w.close(duplicate);
    w.settled(duplicate);
    w.settled(c); // no recorded close on c
    assert!(!w.eligible());
    w.restart();
    w.close(c);
    w.settled(duplicate); // same numeric birth, wrong subject
    assert!(!w.eligible());
    w.settled(c);
    assert!(w.covered(None));
    for gap in [
        Gap::AnyAccess,
        Gap::Internal,
        Gap::Alias,
        Gap::UntrackedGrant,
        Gap::Adapter,
    ] {
        assert!(!w.covered(Some(gap)));
    }
    // A late observer cannot construct the missing prefix by seeing START.
    w.continuous = false;
    w.restart();
    assert!(!w.eligible());
}

// In this *synthetic* history the holder may have started independent
// work. Closing its initiating object is not a receipt for a different
// lower owner. No media effect of GROW, SET_INFO or a close is inferred.
fn first_fill(model: Model, seal_at: usize, independent: bool) -> (u8, u8) {
    let mut w = Window::first(model);
    let f = file(Hdd, Whole, 1);
    let mut issued = false;
    let mut origin = b'A';
    let mut initial = None;
    // A same-object request finishes before CLOSE. An independently owned
    // effect can survive it in the second fixture.
    let effect_at = if independent { 4 } else { 3 };
    let close_at = if independent { 3 } else { 4 };
    for event in 0..=6 {
        if event == seal_at {
            w.armed = true;
            w.restart();
        }
        if initial.is_none() && w.covered(None) {
            initial = Some(origin);
        }
        match event {
            0 => issued = w.reserve(f),
            1 if issued => w.granted(f),
            2 if issued => w.cleanup(f),
            at if issued && at == close_at => w.close(f),
            at if issued && at == effect_at => origin = b'B', // synthetic out-of-path child
            5 if issued => w.settled(f),
            _ => (),
        }
    }
    (
        initial.expect("should be able to fill after settlement"),
        origin,
    )
}

#[test]
fn an_invisible_prior_effect_is_not_repaired_by_starting_cold() {
    use super::super::{
        Outcome, cache_io, commit, complete, read, run_trace, trace, transfer, warm,
    };
    let mut calls = warm(0, 1);
    calls.extend([
        read(2, 0, 1),
        cache_io(3, 2, None),
        transfer(3, 0, 1),
        complete(3, "ok", 1),
        commit(2, 3),
    ]);
    for independent in [false, true] {
        for model in [
            Model::Normal,
            Model::CountSuccess,
            Model::ReleaseAtCleanup,
            Model::ForgetOnRestart,
            Model::ReleaseAtClose,
        ] {
            let mut stale = Vec::new();
            for n in 0..=6 {
                let (initial, actual) = first_fill(model, n, independent);
                // Replay receives exactly the history its interception point saw.
                // The independent owner knows the additional applied byte.
                let result = run_trace(&trace(&format!("{initial:02x}"), &calls));
                assert_eq!(result.evidence().outcome, Outcome::Passed);
                assert_eq!(result.caller_result(2).unwrap().data(), vec![initial]);
                if initial != actual {
                    stale.push(n);
                }
            }
            let expected: &[usize] = match model {
                Model::Normal => &[],
                Model::CountSuccess => &[1],
                Model::ReleaseAtClose if !independent => &[],
                Model::ReleaseAtCleanup | Model::ForgetOnRestart if !independent => &[1, 2, 3],
                Model::ForgetOnRestart | Model::ReleaseAtClose | Model::ReleaseAtCleanup => {
                    &[1, 2, 3, 4]
                }
            };
            assert_eq!(stale, expected, "{model:?} independent={independent}");
        }
    }
}

// Stronger hypothetical fallback: prevent *every* new direct raw open
// (including zero-access and query-only) on both whole and partition paths.
// No evidence that Windows forwards them all here or remains usable.
#[test]
fn raw_entrance_restriction_must_cover_more_than_writable_opens() {
    let policy = [NoRaw, VolumeHead];
    let refresh = request(Hdd, Whole, Interface, UPDATE);
    let read = Request {
        access: Rights::Read,
        ..refresh
    };
    assert_eq!(issue(&[Open, VolumeHead], read), [Event::Consumed]);
    assert_eq!(issue(&policy, read), [Event::OpenDenied]);
    assert_eq!(
        issue(&policy, request(Hdd, Partition, NewName, GET_LAYOUT)),
        [Event::OpenDenied]
    ); // collateral denial
    assert_eq!(
        issue(&policy, request(System, Whole, Interface, GROW)),
        [Event::Consumed, Event::DerivedAtDisk]
    );
}

fn raw_coverage(w: &Window, gap: Option<Gap>, ssd_volume_impossible: bool) -> bool {
    use Reach::*;
    let bound = request(Hdd, Volume, Held, SET_ATTRIBUTES).object;
    let policy = [NoRaw, VolumeHead];
    if !w.eligible() {
        return false;
    }
    let required = |r: Request| match (r.object.door, r.origin) {
        (_, Internal) if gap == Some(Gap::Internal) => DirectToConsumer,
        (_, Internal) => ExcludedByConstruction,
        (Volume, _) if gap == Some(Gap::AnyAccess) => Unknown,
        (Volume, _) if r.object.subject == Ssd && ssd_volume_impossible => ExcludedByConstruction,
        (Volume, _) => ControlOnly(r.object),
        (_, Interface) if gap == Some(Gap::Alias) => Unknown,
        (_, NewName | Interface) => OpenOnly(r.object),
        (_, Held | Duplicate) if gap == Some(Gap::UntrackedGrant) => ControlOnly(r.object),
        (_, Held | Duplicate) => ExcludedByConstruction,
    };
    let outside = if gap == Some(Gap::Adapter) {
        Unknown
    } else {
        ExcludedByConstruction
    };
    qualifies(
        &policy,
        required,
        [outside; 2],
        Outstanding::Settled,
        [Some(&[bound]), None],
    )
}

// Nothing in the raw restriction implies these external premises. In
// particular, a file-system callback cannot stand in for a non-handle issuer
// and an unmounted cache partition does not have an NTFS instance.
#[test]
fn a_conditional_cut_without_parent_or_child_control_filters() {
    let mut window = Window::first(Model::Normal);
    let old = file(Ssd, Partition, 5);
    assert!(window.reserve(old)); // includes a possible read-only handle
    window.granted(old);
    window.armed = true;
    let policy = [NoRaw, VolumeHead];
    assert!(!raw_coverage(&window, None, true));
    window.close(old);
    assert!(!raw_coverage(&window, None, true));
    window.settled(old);
    assert!(raw_coverage(&window, None, true));
    assert!(!raw_coverage(&window, None, false));
    for gap in [
        Gap::Alias,
        Gap::AnyAccess,
        Gap::UntrackedGrant,
        Gap::Internal,
        Gap::Adapter,
    ] {
        assert!(!raw_coverage(&window, Some(gap), true));
    }
    for r in obligations() {
        let direct = r.object.door != Volume;
        if !direct && (r.object.subject == Ssd || r.origin == Internal) {
            // If this excluded route exists outside the NTFS instance,
            // only the raw-open gate remains. It cannot stop this control.
            assert_eq!(issue(&[NoRaw], r)[0], Event::Consumed);
            continue;
        }
        let expected = match (direct, r.origin) {
            (true, NewName | Interface) => Event::OpenDenied,
            (false, _) => Event::ControlDenied,
            (true, _) => Event::Consumed, // counterfactual: premise is false
        };
        assert_eq!(issue(&policy, r)[0], expected, "{r:?}");
    }
}

// The first request and its accounting must use the same admission
// decision on both media. A checked revision protects any external
// qualification that runs outside the guard. This models admission only.
struct Admission {
    owner: Arc<()>,
    w: Window,
    revision: Option<u8>,
}

// A private host identity. Holding this token does not prove I/O completion.
struct Check {
    owner: Arc<()>,
    revision: u8,
}

impl Admission {
    fn new() -> Self {
        Self {
            w: Window::first(Model::Normal),
            revision: Some(0),
            owner: Arc::new(()),
        }
    }

    fn begin(&mut self) -> Option<Check> {
        self.w.armed = true;
        self.revision
            .filter(|_| self.w.eligible())
            .map(|revision| Check {
                owner: Arc::clone(&self.owner),
                revision,
            })
    }

    fn changed(&mut self, continuous: bool) {
        self.revision = self.revision.and_then(|v| v.checked_add(1));
        self.w.continuous &= continuous;
    }

    // Supplied premises have to describe the same protected interval.
    fn finish(&mut self, check: Check, gap: Option<Gap>, ssd_volume_impossible: bool) -> bool {
        if !Arc::ptr_eq(&check.owner, &self.owner) || self.revision != Some(check.revision) {
            return false;
        }
        // Consume all other samples of this same interval, even on failure.
        self.changed(true);
        self.revision.is_some() && raw_coverage(&self.w, gap, ssd_volume_impossible)
    }
}

#[test]
fn the_raw_gate_and_both_reservations_share_one_decision_point() {
    use std::sync::Mutex;
    for early in 0u8..4 {
        let lock = Mutex::new(Admission::new());
        let files = [file(Hdd, Whole, 11), file(Ssd, Partition, 12)];
        let prechecked = files.map(|_| !lock.lock().unwrap().w.armed);
        let mut forwarded = [false; 2];
        for i in 0..2 {
            if early & (1 << i) != 0 {
                forwarded[i] = lock.lock().unwrap().w.reserve(files[i]);
            }
        }
        // No wait while holding the guard. Both orderings of each
        // reservation versus the cut are exercised without a timing race.
        let active = std::thread::scope(|s| {
            s.spawn(|| {
                let mut g = lock.lock().unwrap();
                g.begin().is_some_and(|proof| g.finish(proof, None, true))
            })
            .join()
            .unwrap()
        });
        for i in 0..2 {
            if early & (1 << i) == 0 {
                forwarded[i] = lock.lock().unwrap().w.reserve(files[i]);
            }
        }
        assert_eq!(active, early == 0);
        assert_eq!(forwarded, [early & 1 != 0, early & 2 != 0]);
        if active {
            assert_eq!(forwarded, [false, false]);
            assert_eq!(prechecked, [true, true]); // both would escape on stale checks
        }
        let mut g = lock.into_inner().unwrap();
        for i in 0..2 {
            if forwarded[i] {
                g.w.failed_after_issue(files[i]);
                assert!(g.begin().is_none());
                g.w.settled(files[i]);
            }
        }
        if !active {
            let fresh = g.begin().unwrap();
            assert!(g.finish(fresh, None, true));
        }
    }
}

#[test]
fn a_gone_and_recreated_entrance_is_not_the_old_verified_interval() {
    let mut g = Admission::new();
    let old = g.begin().unwrap();
    g.changed(true);
    assert!(!g.finish(old, None, true));
    let fresh = g.begin().unwrap();
    assert!(g.finish(fresh, None, true));
    let check = g.begin().unwrap();
    assert!(!g.finish(check, Some(Gap::Adapter), true));
    let interrupted = g.begin().unwrap();
    g.changed(false);
    g.changed(true);
    assert!(!g.finish(interrupted, None, true));
    assert!(g.begin().is_none());

    let mut exhausted = Admission::new();
    let before = exhausted.begin().unwrap();
    for _ in 0..=u8::MAX {
        exhausted.changed(true);
    }
    assert!(!exhausted.finish(before, None, true));
    assert!(exhausted.begin().is_none());
}

#[test]
fn another_owners_equal_revision_is_not_a_fresh_proof() {
    let mut first = Admission::new();
    let mut second = Admission::new();
    let stale = first.begin().unwrap();
    let current = second.begin().unwrap();
    let duplicate = second.begin().unwrap();
    assert!(!second.finish(stale, None, true));
    assert!(second.finish(current, None, true));
    assert!(!second.finish(duplicate, None, true));
    let unproved_ssd = second.begin().unwrap();
    assert!(!second.finish(unproved_ssd, None, false));
}
