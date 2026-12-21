//! Host experiment only. One new independent read on the verified origin,
//! after local rejection of the held mutation. No cache fill, shared output,
//! second submission of an old request, or unverified target substitution.
use super::super::History;
use super::*;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Origin,
    WaitForOrder,
    Refuse,
}

#[derive(Clone)]
struct Read {
    target: Option<u8>,
    path_verified: bool,
    request: u8,
    bytes: Range<u64>,
    private_output: bool,
}

const ORIGIN: u8 = 1;
const WRITER: Range<u64> = 4096..8192;

fn route(g: &Gate, q: &Read) -> Route {
    if q.target != Some(ORIGIN)
        || !q.path_verified
        || !q.private_output
        || q.request != 11
        || q.bytes.start >= q.bytes.end
        || q.bytes.end > 16384
    {
        return Route::Refuse;
    }
    if g.change != Change::Replied
        || g.prior != Transfer::Done && q.bytes.start < WRITER.end && WRITER.start < q.bytes.end
    {
        return Route::WaitForOrder;
    }
    Route::Origin
}

// No lower call or output mutation on refusal or wait.
fn issue(g: &Gate, q: &Read, origin: &[u8; 16384]) -> Result<Vec<u8>, Route> {
    match route(g, q) {
        Route::Origin => Ok(origin[q.bytes.start as usize..q.bytes.end as usize].to_vec()),
        other => Err(other),
    }
}

struct Trial {
    g: Gate,
    h: History,
}
impl Trial {
    fn step(&mut self, a: Action, want: Effect) {
        let got = self.g.step(a);
        assert_eq!(got, want, "{a:?}");
        self.h.observe(a, got).unwrap();
    }
    fn accept(&mut self, actions: &[Action]) {
        for &a in actions {
            self.step(a, Accepted);
        }
    }
}

fn read() -> Read {
    Read {
        target: Some(ORIGIN),
        path_verified: true,
        request: 11,
        bytes: 8192..12288,
        private_output: true,
    }
}

#[test]
fn independent_origin_read_and_ordered_flush_do_not_restart_cache() {
    for old in [Source(9), Hit(9)] {
        for exit in [false, true] {
            let mut t = Trial {
                g: Gate::new(Fault::None),
                h: History::default(),
            };
            t.accept(&[
                PriorSend,
                Admit(old),
                Reserve(old),
                Send(old),
                Hold,
                CancelIo(old),
            ]);
            assert_eq!(route(&t.g, &read()), Route::WaitForOrder);
            t.step(Claim, Wait);
            t.step(Interrupt(Cause::Deadline), Local(Cause::Deadline));
            t.step(Interrupt(Cause::Deadline), Wait);
            if exit {
                t.step(Interrupt(Cause::ServiceExit), Wait);
            }
            for a in [
                Claim,
                Forward,
                Reply,
                Flush,
                Reopen(true),
                Admit(Hit(12)),
                Admit(Source(13)),
            ] {
                t.step(a, Wait);
            }
            // Separate immutable synthetic origin, private output and late child data.
            let mut origin = [0x31u8; 16384];

            let q = read();
            assert_eq!(route(&t.g, &q), Route::Origin);
            let mut output = issue(&t.g, &q, &origin).unwrap();
            for (bytes, want) in [
                (0..4096, Route::Origin),
                (4095..4097, Route::WaitForOrder),
                (4096..8192, Route::WaitForOrder),
                (8191..8193, Route::WaitForOrder),
                (8192..12288, Route::Origin),
                (8192..8192, Route::Refuse),
                (12288..16385, Route::Refuse),
            ] {
                assert_eq!(route(&t.g, &Read { bytes, ..read() }), want);
            }
            for bad in [
                Read {
                    target: None,
                    ..read()
                },
                Read {
                    target: Some(2),
                    ..read()
                },
                Read {
                    path_verified: false,
                    ..read()
                },
                Read {
                    request: 9,
                    ..read()
                },
                Read {
                    private_output: false,
                    ..read()
                },
            ] {
                assert_eq!(issue(&t.g, &bad, &origin), Err(Route::Refuse));
            }
            let ordered = Read {
                bytes: WRITER,
                ..read()
            };
            assert_eq!(issue(&t.g, &ordered, &origin), Err(Route::WaitForOrder));
            origin[4096..8192].fill(0x52);
            t.accept(&[PriorDone, Flush, Flushed]);
            assert_eq!(issue(&t.g, &ordered, &origin).unwrap(), vec![0x52; 4096]);
            t.step(Reclaim, if old == Hit(9) { Wait } else { Accepted });
            t.step(Reopen(true), Wait);
            assert_eq!(t.h.live().collect::<Vec<_>>(), vec![old]);
            assert!(t.g.children.busy());
            let mut survivor = Some(t.g);
            assert!(Gate::successor(&mut survivor, true).is_none());
            t.g = survivor.unwrap();
            // Separate suffix: only a real matching terminal settles the old child.
            t.accept(&[Terminal(old)]);
            let publish = t.g.step(Publish(old));
            if publish == Accepted {
                output.fill(0x99);
            }
            t.h.observe(Publish(old), publish).unwrap();
            assert_eq!(publish, Wait);
            t.step(Reserve(Store(9)), Wait);
            assert_eq!(output, [0x31; 4096]);
            if old == Hit(9) {
                t.accept(&[Reclaim]);
            }
            t.step(Reopen(false), Wait);
            t.step(Reopen(true), if exit { Wait } else { Accepted });
        }
    }
}

mod write;
