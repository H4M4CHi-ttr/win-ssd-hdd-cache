//! Synthetic only. The generation plane is updated at application, before
//! either log is retained. It is not derived from either log or the byte value.
//! No claim that a physical device provides these snapshots.
use super::*;

const SIZE: usize = 1024;
const SESSION: u64 = 17;
const BASE: u64 = 0x2000;
const ISSUE: u64 = 42;
const OLD: u64 = 41;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cut {
    AtTerminal,
    BeforeTerminal,
    AfterOtherWriter,
    FromRetainedLog,
}

#[derive(Clone)]
struct Witness {
    session: u64,
    base: u64,
    ticket: Ticket,
    issue: u64,
    cut: Cut,
    exclusive: bool,
    before: Vec<u64>,
    after: Vec<u64>,
}

struct World {
    lower: Lower,
    generations: Vec<u64>,
    before: Vec<u64>,
}
impl World {
    fn execute(first: bool, tail: Option<u8>) -> Self {
        let mut w = Self {
            lower: Lower {
                owner: B,
                closed: false,
                effects: Vec::new(),
                image: [0x31; SIZE],
            },
            generations: vec![OLD; SIZE],
            before: vec![OLD; SIZE],
        };
        if first {
            w.apply(0..256, 0x42);
        }
        if let Some(value) = tail {
            w.apply(768..1024, value);
        }
        w.lower.closed = true;
        w
    }
    fn apply(&mut self, r: std::ops::Range<usize>, value: u8) {
        self.generations[r.clone()].fill(ISSUE);
        self.lower.apply(r.start, r.len(), value);
    }
    fn snapshot(&self, cut: Cut) -> Witness {
        Witness {
            session: SESSION,
            base: BASE,
            ticket: B,
            issue: ISSUE,
            cut,
            exclusive: true,
            before: self.before.clone(),
            after: self.generations.clone(),
        }
    }
    fn overwrite(&mut self) {
        self.generations[768..].fill(ISSUE + 1);
        self.lower.image[768..].fill(0x99);
    }
}

#[derive(Debug, PartialEq)]
enum Audit {
    MissingWitness,
    InsufficientScope,
    MissingStream,
    StreamConflict,
    MissingEffect(Vec<std::ops::Range<usize>>),
    UnsupportedEffect,
    Verified,
}

// Do not give the older join a chance to release the parent on a witness failure.
fn assess(lower: &Lower, events: &[Event], w: Option<&Witness>) -> (Audit, Join) {
    let hold = |reason| (reason, baseline(&[]));
    let Some(w) = w else {
        return hold(Audit::MissingWitness);
    };
    if w.session != SESSION
        || w.base != BASE
        || w.ticket != B
        || w.issue != ISSUE
        || w.cut != Cut::AtTerminal
        || !w.exclusive
        || w.before.len() != SIZE
        || w.after.len() != SIZE
        || w.before.iter().any(|&v| v >= w.issue)
        || w.after
            .iter()
            .zip(&w.before)
            .any(|(&v, &p)| v != p && v != w.issue)
    {
        return hold(Audit::InsufficientScope);
    }
    if lower.owner != B || !lower.closed {
        return hold(Audit::MissingStream);
    }
    let mut declared = [false; SIZE];
    for &(offset, len, _) in &lower.effects {
        let Some(end) = offset.checked_add(len).filter(|&n| n <= SIZE) else {
            return hold(Audit::StreamConflict);
        };
        if len == 0 || declared[offset..end].contains(&true) {
            return hold(Audit::StreamConflict);
        }
        declared[offset..end].fill(true);
    }
    // Compare all bytes, including bytes absent from both retained records.
    let mut missing = vec![];
    let mut unsupported = false;
    let mut i = 0;
    while i < SIZE {
        if w.after[i] == w.issue && !declared[i] {
            let start = i;
            while i < SIZE && w.after[i] == w.issue && !declared[i] {
                i += 1;
            }
            missing.push(start..i);
        } else {
            unsupported |= declared[i] && w.after[i] != w.issue;
            i += 1;
        }
    }
    if !missing.is_empty() {
        return hold(Audit::MissingEffect(missing));
    }
    if unsupported {
        return hold(Audit::UnsupportedEffect);
    }
    match checked(Some(lower), events) {
        (Verdict::Incomplete, _) => hold(Audit::MissingStream),
        (Verdict::Mismatch, _) => hold(Audit::StreamConflict),
        (Verdict::Matched, j) => (Audit::Verified, j),
    }
}

fn expect_hold(lower: &Lower, events: &[Event], w: Option<&Witness>, expected: Audit) {
    let (reason, mut j) = assess(lower, events, w);
    assert_eq!(reason, expected);
    assert_eq!(j.flush(), Wait);
    assert_eq!(j.batch.counts, [1, 0, 0, 0]);
    assert!(!j.batch.finish(7));
    assert!(j.batch.split[&7].summary().is_none());
}

#[test]
fn common_loss_must_hold() {
    for first in [false, true] {
        for byte in [0x31, 0x43] {
            let honest = World::execute(first, None);
            let mut lost = World::execute(first, Some(byte));
            let witness = lost.snapshot(Cut::AtTerminal);
            // Both retained streams lose the same final transfer.
            lost.lower.effects.pop().unwrap();
            let events = captured(first, None, Some(usize::from(first)));
            assert_eq!(honest.lower.effects, lost.lower.effects);
            assert_eq!(honest.lower.image == lost.lower.image, byte == 0x31);
            let (old, mut blind) = checked(Some(&lost.lower), &events);
            assert_eq!(old, Verdict::Matched);
            assert_eq!(blind.flush(), Accepted);
            expect_hold(
                &lost.lower,
                &events,
                Some(&witness),
                Audit::MissingEffect(std::iter::once(768..1024).collect::<Vec<_>>()),
            );
            let (v, mut ok) = assess(
                &honest.lower,
                &events,
                Some(&honest.snapshot(Cut::AtTerminal)),
            );
            assert_eq!(v, Audit::Verified);
            assert_eq!(ok.flush(), Accepted);
            assert_eq!(ok.flush(), Wait);
            // A missing collector seal never licenses even an honest prefix.
            expect_hold(
                &honest.lower,
                &captured(first, None, None),
                Some(&honest.snapshot(Cut::AtTerminal)),
                Audit::MissingStream,
            );
        }
    }
}

#[test]
fn later_overwrite_erases_latest_only_evidence() {
    let mut a = World::execute(true, None);
    let mut b = World::execute(true, Some(0x43));
    let at_terminal = b.snapshot(Cut::AtTerminal);
    b.lower.effects.pop().unwrap();
    a.overwrite();
    b.overwrite();
    assert_eq!(a.lower.image, b.lower.image);
    assert_eq!(a.generations, b.generations);
    let input = captured(true, None, Some(1));
    for w in [&a, &b] {
        expect_hold(
            &w.lower,
            &input,
            Some(&w.snapshot(Cut::AfterOtherWriter)),
            Audit::InsufficientScope,
        );
        // Even a mislabelled snapshot contains a generation later than this issue.
        expect_hold(
            &w.lower,
            &input,
            Some(&w.snapshot(Cut::AtTerminal)),
            Audit::InsufficientScope,
        );
    }
    expect_hold(
        &b.lower,
        &input,
        Some(&at_terminal),
        Audit::MissingEffect(std::iter::once(768..1024).collect::<Vec<_>>()),
    );
}

#[test]
fn missing_or_ambiguous_identity_and_coverage_never_release() {
    let world = World::execute(true, Some(0x43));
    let obs = captured(true, Some(0x43), Some(2));
    let good = world.snapshot(Cut::AtTerminal);
    expect_hold(&world.lower, &obs, None, Audit::MissingWitness);
    for change in 0..13 {
        let mut w = good.clone();
        match change {
            0 => w.session += 1,
            1 => w.ticket.epoch += 1,
            2 => w.ticket.child += 1,
            3 => w.ticket.parent += 1,
            4 => w.base += 1,
            5 => w.issue += 1,
            6 => w.cut = Cut::BeforeTerminal,
            7 => w.exclusive = false,
            8 => w.before.clear(),
            9 => w.after.truncate(768),
            10 => w.before[768] = ISSUE,
            11 => w.after[768] = OLD - 1,
            _ => w.cut = Cut::FromRetainedLog,
        }
        expect_hold(&world.lower, &obs, Some(&w), Audit::InsufficientScope);
    }
    let mut wrong = good.clone();
    wrong.after[768] = OLD;
    expect_hold(&world.lower, &obs, Some(&wrong), Audit::UnsupportedEffect);
    let (v, mut ok) = assess(&world.lower, &obs, Some(&good));
    assert_eq!(v, Audit::Verified);
    assert_eq!(ok.flush(), Accepted);
}
#[test]
fn a_single_generation_per_block_cannot_prove_all_bytes() {
    let full = World::execute(true, Some(0x31));
    let short = World::execute(true, None);
    assert_eq!(full.lower.image, short.lower.image);
    assert_eq!(
        full.generations.iter().max(),
        short.generations.iter().max()
    );
    let mut coarse = full.snapshot(Cut::AtTerminal);
    coarse.before = vec![OLD];
    coarse.after = vec![ISSUE];
    let input = captured(true, None, Some(1));
    expect_hold(
        &short.lower,
        &input,
        Some(&coarse),
        Audit::InsufficientScope,
    );
}

#[test]
fn shared_truncation_of_the_witness_itself_is_unobservable() {
    let honest = World::execute(true, None);
    let mut lost = World::execute(true, Some(0x31));
    lost.lower.effects.pop().unwrap();
    // Fault injection: the witness claims complete, exclusive coverage but
    // silently reuses the old version on every byte of the missing transfer.
    let mut false_witness = lost.snapshot(Cut::AtTerminal);
    false_witness.after[768..].fill(OLD);
    assert_eq!(honest.generations, false_witness.after);
    assert_eq!(honest.lower.effects, lost.lower.effects);
    assert_eq!(honest.lower.image, lost.lower.image);
    let input = captured(true, None, Some(1));
    let (v, mut blind) = assess(&lost.lower, &input, Some(&false_witness));
    assert_eq!(v, Audit::Verified); // intentional false acceptance under a broken premise
    assert_eq!(blind.flush(), Accepted);
    false_witness.cut = Cut::FromRetainedLog;
    expect_hold(
        &lost.lower,
        &input,
        Some(&false_witness),
        Audit::InsufficientScope,
    );
}

mod overlapping;
