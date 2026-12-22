//! Paired synthetic worlds. No real lower provider is assumed.
//! Lower does not consume collector events, Seal counts or reported lengths.
use super::*;

struct Lower {
    owner: Ticket,
    closed: bool,
    effects: Vec<(usize, usize, u8)>,
    image: [u8; 1024],
}
impl Lower {
    fn run(first: bool, tail: Option<u8>) -> Self {
        let mut l = Self {
            owner: B,
            closed: false,
            effects: Vec::new(),
            image: [0x31; 1024],
        };
        if first {
            l.apply(0, 256, 0x42);
        }
        if let Some(value) = tail {
            l.apply(768, 256, value);
        }
        l.closed = true;
        l
    }
    fn apply(&mut self, start: usize, len: usize, value: u8) {
        assert!(!self.closed);
        self.image[start..start + len].fill(value);
        self.effects.push((start, len, value));
    }
}

// Independent collection fixture: its input is the visible stream only.
fn captured(first: bool, tail: Option<u8>, count: Option<usize>) -> Vec<Event> {
    let mut record = vec![Sent, Complete(End::Error, 0)];
    if first {
        record.push(FIRST);
    }
    if let Some(byte) = tail {
        record.push(Fragment {
            seq: usize::from(first),
            offset: 768,
            len: 256,
            byte,
        });
    }
    if let Some(n) = count {
        record.push(Seal {
            count: n,
            loss: false,
        });
    }
    record
}
fn baseline(events: &[Event]) -> Join {
    let mut j = Join::new(Source(9));
    finish_a(&mut j);
    for &e in events {
        j.push(B, e);
    }
    j
}

#[test]
fn absent_seal_never_means_an_empty_suffix() {
    for prefix in [false, true] {
        let l = Lower::run(prefix, Some(0x43));
        let input = captured(prefix, None, None);
        let mut j = baseline(&input);
        assert_eq!(j.flush(), Wait);
        assert!(j.batch.split[&7].summary().is_none());
        assert_eq!(j.batch.counts, [1, 0, 0, 0]);
        assert_eq!(l.image[1023], 0x43);
    }
}

// Audit the entire bounded collection before passing anything to the join.
// Absence of a final seal cannot be repaired by counting visible fragments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Incomplete,
    Mismatch,
    Matched,
}
fn checked(lower: Option<&Lower>, events: &[Event]) -> (Verdict, Join) {
    let mut j = baseline(&[]);
    let Some(l) = lower.filter(|x| x.closed && x.owner == B) else {
        return (Verdict::Incomplete, j);
    };
    let mut stream = Stream::default();
    let mut complete = false;
    for &event in events {
        match stream.push(event, l.image.len()) {
            Conflict => return (Verdict::Mismatch, j),
            Applied => complete = true,
            _ => {}
        }
    }
    if !complete {
        return (Verdict::Incomplete, j);
    }
    if !stream
        .fragments
        .values()
        .copied()
        .eq(l.effects.iter().copied())
    {
        return (Verdict::Mismatch, j);
    }
    for &event in events {
        j.push(B, event);
    }
    (Verdict::Matched, j)
}

#[test]
fn indistinguishable_prefixes_have_different_lower_obligations() {
    for prefix in [false, true] {
        let observed = captured(prefix, None, Some(usize::from(prefix)));
        let honest = Lower::run(prefix, None);
        for byte in [0x43, 0x31] {
            let lost = Lower::run(prefix, Some(byte));
            assert_eq!(honest.image == lost.image, byte == 0x31);
            assert_ne!(honest.effects, lost.effects);
            // Same collector input. The previous assumption accepts both.
            let mut blind = baseline(&observed);
            assert_eq!(blind.flush(), Accepted);
            let (v, mut ok) = checked(Some(&honest), &observed);
            assert_eq!(v, Verdict::Matched);
            assert_eq!(ok.flush(), Accepted);
            let (v, mut bad) = checked(Some(&lost), &observed);
            assert_eq!(v, Verdict::Mismatch);
            assert_eq!(bad.flush(), Wait);
            assert!(!bad.batch.finish(7));
            assert_eq!(bad.batch.counts, [1, 0, 0, 0]);
            let missing = captured(prefix, None, None);
            for world in [&lost, &honest] {
                let (v, mut absent) = checked(Some(world), &missing);
                assert_eq!(v, Verdict::Incomplete);
                assert_eq!(absent.flush(), Wait);
            }
        }
    }
}

#[test]
fn correct_count_alone_does_not_identify_the_tail() {
    let actual = Lower::run(true, Some(0x43));
    let mut wrong = captured(true, Some(0x43), Some(2));
    for substitute in [
        Fragment {
            seq: 1,
            offset: 512,
            len: 256,
            byte: 0x43,
        },
        Fragment {
            seq: 1,
            offset: 768,
            len: 255,
            byte: 0x43,
        },
        Fragment {
            seq: 1,
            offset: 768,
            len: 256,
            byte: 0x31,
        },
    ] {
        wrong[3] = substitute;
        let (v, mut j) = checked(Some(&actual), &wrong);
        assert_eq!(v, Verdict::Mismatch);
        assert_eq!(j.flush(), Wait);
    }
    let (v, mut j) = checked(Some(&actual), &captured(true, None, Some(2)));
    assert_eq!(v, Verdict::Incomplete);
    assert_eq!(j.flush(), Wait);
}

#[test]
fn independent_history_must_itself_be_available_and_bound() {
    let record = captured(true, Some(0x43), Some(2));
    let mut incomplete = Lower::run(true, Some(0x43));
    incomplete.closed = false;
    let mut stale = Lower::run(true, Some(0x43));
    stale.owner.epoch += 1;
    for l in [None, Some(&incomplete), Some(&stale)] {
        let (v, mut j) = checked(l, &record);
        assert_eq!(v, Verdict::Incomplete);
        assert_eq!(j.flush(), Wait);
        assert!(j.batch.split[&7].summary().is_none());
    }
}

#[test]
fn late_seal_and_tail_in_either_order_require_both() {
    let actual = Lower::run(true, Some(0x43));
    for suffix in [[LAST, TWO], [TWO, LAST]] {
        let mut events = captured(true, None, None);
        for e in suffix {
            let (v, mut j) = checked(Some(&actual), &events);
            assert_eq!(v, Verdict::Incomplete);
            assert_eq!(j.flush(), Wait);
            events.push(e);
        }
        events.push(LAST);
        let (v, mut j) = checked(Some(&actual), &events);
        assert_eq!(v, Verdict::Matched);
        assert_eq!(&j.batch.case.origin[2048..3072], &actual.image);
        assert_eq!(
            j.batch.split[&7].summary().unwrap().affected,
            [0..2304, 2816..3072]
        );
        assert_eq!(j.flush(), Accepted);
        assert_eq!(j.flush(), Wait);
    }
}

mod generation_cut;
