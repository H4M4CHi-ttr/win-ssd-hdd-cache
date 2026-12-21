//! One extra ordered WRITE before the dependent FLUSH. Synthetic bytes only.
//! 4 KiB lines. Old ranges are origin-relative even for SSD-side children.
//! Conservative candidate: wait on any common line, including a private fill.
use super::*;

const LINE: usize = 4096;
const SIZE: usize = 4 * LINE;
const PENDING: u8 = 60;
const PRIOR: u8 = 2; // [4096,8192)

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Queued,
    Sent,
    Refused,
    Ended,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Decision {
    WaitOrder,
    Reject,
    Submit,
    NoRetry,
}

fn mask(r: &Range<usize>) -> Option<u8> {
    if r.start >= r.end || r.end > SIZE {
        return None;
    }
    Some((r.start / LINE..=(r.end - 1) / LINE).fold(0, |m, n| m | (1 << n)))
}

struct Case {
    t: Trial,
    old: Child,
    old_range: Option<Range<usize>>,
    bytes: Range<usize>,
    state: State,
    origin: [u8; SIZE],
    invalid: u8,
    writers: u8,
    sends: usize,
}

impl Case {
    fn new(old: Child, bytes: Range<usize>) -> Self {
        let mut t = Trial {
            g: Gate::new(Fault::None),
            h: History::default(),
        };
        t.accept(&[PriorSend]);
        let first = if old == Store(9) { Source(9) } else { old };
        t.accept(&[Admit(first), Reserve(first), Send(first)]);
        if first != old {
            t.accept(&[Terminal(first), Reserve(old), Send(old)]);
        }
        t.accept(&[Hold, CancelIo(old)]);
        t.step(Interrupt(Cause::Deadline), Local(Cause::Deadline));
        t.step(Forward, Wait);
        t.accept(&[Block(PENDING)]);
        Self {
            t,
            old,
            old_range: Some(8200..8300),
            bytes,
            state: State::Queued,
            origin: [0x31; SIZE],
            invalid: 0,
            writers: 0,
            sends: 0,
        }
    }

    fn reject(&mut self) -> Decision {
        assert_eq!(self.state, State::Queued);
        self.state = State::Refused;
        self.t.accept(&[Clear(PENDING)]);
        Decision::Reject
    }

    fn attempt(&mut self, target: Option<u8>, path_ok: bool, independent: bool) -> Decision {
        if self.state != State::Queued {
            return Decision::NoRetry;
        }
        let Some(lines) = mask(&self.bytes) else {
            return self.reject();
        };
        let Some(old_lines) = self.old_range.as_ref().and_then(mask) else {
            return self.reject();
        };
        let g = &self.t.g;
        if target != Some(ORIGIN)
            || !path_ok
            || !independent
            || g.change != Change::Replied
            || g.flush != Transfer::Reserved
            || g.children.jobs.values().any(|job| job.permitted)
        {
            return self.reject();
        }
        let live = g.children.jobs.values().any(|job| job.busy());
        if (live && lines & old_lines != 0) || (g.prior != Transfer::Done && lines & PRIOR != 0) {
            return Decision::WaitOrder;
        }
        self.invalid |= lines;
        self.writers = lines;
        self.state = State::Sent;
        self.sends += 1;
        Decision::Submit
    }
    fn submit(&mut self) -> Decision {
        self.attempt(Some(ORIGIN), true, true)
    }
    fn apply(&mut self, n: usize) {
        assert_eq!(self.state, State::Sent);
        let lines = mask(&self.bytes).unwrap();
        assert_eq!(self.invalid & lines, lines);
        assert_eq!(self.writers, lines);
        assert!(n <= self.bytes.len());
        self.origin[self.bytes.start..self.bytes.start + n].fill(0x52);
    }
    fn terminal(&mut self) {
        assert_eq!(self.state, State::Sent);
        self.state = State::Ended;
        self.writers = 0;
        self.t.accept(&[Clear(PENDING)]);
    }
    fn flush(&mut self) -> Effect {
        if matches!(self.state, State::Queued | State::Sent) {
            return Wait;
        }
        let effect = self.t.g.step(Flush);
        self.t.h.observe(Flush, effect).unwrap();
        effect
    }
    fn settle_old(&mut self) {
        self.t.accept(&[Terminal(self.old)]);
        self.t.step(Publish(self.old), Wait);
        if self.old == Source(9) {
            self.t.step(Reserve(Store(9)), Wait);
        }
        self.t.accept(&[Reclaim]);
    }
}

#[test]
fn line_conflict_and_flush_frontier() {
    for child in [Hit(9), Source(9), Store(9)] {
        for (bytes, prior, old) in [
            (0..4096, false, false),
            (4095..4097, true, false),
            (4096..8192, true, false),
            (8191..8193, true, true),
            (8192..8200, false, true),
            (8200..8300, false, true),
            (12287..12289, false, true),
            (12288..16384, false, false),
        ] {
            for old_first in [false, true] {
                let mut c = Case::new(child, bytes.clone());
                let expected = |blocked| {
                    if blocked {
                        Decision::WaitOrder
                    } else {
                        Decision::Submit
                    }
                };
                assert_eq!(c.submit(), expected(prior || old), "{child:?} {bytes:?}");
                assert_eq!(c.flush(), Wait);
                if old_first {
                    c.settle_old();
                } else {
                    c.t.accept(&[PriorDone]);
                }
                if prior || old {
                    assert_eq!(c.submit(), expected(if old_first { prior } else { old }));
                }
                assert_eq!(c.flush(), Wait);
                if old_first {
                    c.t.accept(&[PriorDone]);
                } else {
                    c.settle_old();
                }
                if c.state == State::Queued {
                    assert_eq!(c.submit(), Decision::Submit);
                }
                c.apply(bytes.len());
                assert_eq!(c.flush(), Wait);
                assert_eq!(c.submit(), Decision::NoRetry);
                c.terminal();
                assert_eq!(c.flush(), Accepted);
                assert_eq!(c.flush(), Wait);
                c.t.accept(&[Flushed]);
                assert_eq!(c.sends, 1);
                for (i, &b) in c.origin.iter().enumerate() {
                    assert_eq!(b, if bytes.contains(&i) { 0x52 } else { 0x31 });
                }
            }
        }
    }
}

#[test]
fn partial_effect_and_unknown_completion_never_license_retry() {
    for child in [Hit(9), Source(9), Store(9)] {
        for prior_first in [false, true] {
            let mut c = Case::new(child, 0..4096);
            assert_eq!(c.submit(), Decision::Submit);
            c.apply(512);
            if prior_first {
                c.t.accept(&[PriorDone]);
            }
            c.t.step(Interrupt(Cause::Deadline), Wait);
            assert_eq!(c.submit(), Decision::NoRetry);
            assert_eq!(c.flush(), Wait);
            assert_eq!(c.writers, 1);
            c.terminal(); // actual lower error terminal, not inferred from timeout
            if !prior_first {
                assert_eq!(c.flush(), Wait);
                c.t.accept(&[PriorDone]);
            }
            assert_eq!(c.flush(), Accepted);
            c.t.accept(&[Flushed]);
            if child == Source(9) {
                c.t.accept(&[Reclaim]);
            } else {
                c.t.step(Reclaim, Wait);
            }
            c.t.step(Reopen(true), Wait);
            assert_eq!(c.t.h.live().collect::<Vec<_>>(), vec![child]);
            assert_eq!(c.invalid, 1);
            assert_eq!(c.sends, 1);
            assert_eq!(&c.origin[..512], &[0x52; 512]);
            assert_eq!(c.origin[512], 0x31);
        }
    }
}

#[test]
fn rejected_or_expired_before_send_has_no_lower_effect() {
    for reason in 0..7 {
        let mut c = Case::new(Hit(9), 0..4096);
        match reason {
            0 => c.old_range = None,
            1 => c.bytes = 0..SIZE + 1,
            2 => c.bytes = 1..1,
            3 => {
                c.bytes = 8192..12288;
                assert_eq!(c.submit(), Decision::WaitOrder);
            }
            _ => {}
        }
        let decision = if reason == 3 {
            c.reject()
        } else {
            c.attempt(
                if reason == 4 { Some(2) } else { Some(ORIGIN) },
                reason != 5,
                reason != 6,
            )
        };
        assert_eq!(decision, Decision::Reject);
        assert_eq!(c.submit(), Decision::NoRetry);
        assert_eq!(c.flush(), Wait);
        c.t.accept(&[PriorDone]);
        assert_eq!(c.flush(), Accepted);
        c.t.accept(&[Flushed]);
        c.t.step(Reopen(true), Wait);
        assert_eq!((c.sends, c.invalid, c.writers), (0, 0, 0));
        assert_eq!(c.origin, [0x31; SIZE]);
    }
}
#[test]
fn no_flush_until_a_conflicting_write_is_settled() {
    for child in [Hit(9), Source(9), Store(9)] {
        let mut c = Case::new(child, 8192..12288);
        c.t.accept(&[PriorDone]);
        assert_eq!(c.submit(), Decision::WaitOrder);
        assert_eq!(c.flush(), Wait);
        assert_eq!(c.sends, 0);
        assert_eq!(c.writers, 0);
        assert_eq!(c.reject(), Decision::Reject);
        assert_eq!(c.flush(), Accepted);
        c.t.accept(&[Flushed]);
        c.t.step(Reopen(true), Wait);
        assert_eq!(c.t.h.live().collect::<Vec<_>>(), vec![child]);
    }
}

mod batch;
mod sequence;

mod split;
