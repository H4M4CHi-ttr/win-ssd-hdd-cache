//! #116. The byte validator has no concept of request incarnation.
//! Use synthetic, non-address WDK labels within a single fixture owner.
//! No call here grants a Windows driver the right to forward a DSM.
use super::super::{
    Accepted, Cause, Claim, Effect, Forward, Local, Log, Reclaim, Reply, Stamp, Wait, Write,
    Written,
};
use super::{Forwarding, handoff::Pending, inspect, list, sample};

#[derive(Debug, Eq, PartialEq)]
struct Packet {
    // IRP label, admission lifetime and backing allocation label.
    identity: [u32; 3],
    bytes: Vec<u8>,
}

fn packets() -> Vec<Packet> {
    let raw = include_str!("../../../../../../../experiments/stack-trace/host/dsm_owner.txt");
    let mut lines = raw.lines();
    let mut packets = Vec::new();
    // This expected mapping is independent of the WDK producer. A buffer
    // beyond InputBufferLength does not supply extra input.
    for (name, identity, offset) in [
        ("initial", [1, 1, 1], 2097152),
        ("tail", [1, 1, 1], 2097152),
        ("peer", [2, 1, 1], 2097152),
        ("reborn", [1, 2, 1], 2097152),
        ("rebound", [1, 1, 2], 2097152),
        ("moved", [1, 1, 1], 2101248),
        ("outside", [1, 1, 1], 67108864),
    ] {
        let fields = lines
            .next()
            .unwrap()
            .split_ascii_whitespace()
            .collect::<Vec<_>>();
        assert_eq!(fields.len(), 8);
        assert_eq!(fields[0], name);
        assert_eq!(fields[4..7], ["14", "002d9404", "48"]);
        let seen = [1, 2, 3].map(|i| fields[i].parse::<u32>().unwrap());
        assert_eq!(seen, identity);
        assert_eq!(fields[7].len(), 96);
        let bytes = (0..96)
            .step_by(2)
            .map(|i| u8::from_str_radix(&fields[7][i..i + 2], 16).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(bytes, list(&[(offset, 4096)]));
        packets.push(Packet {
            identity: seen,
            bytes,
        });
    }
    assert!(lines.next().is_none());
    packets
}

#[derive(Clone, Copy, PartialEq)]
enum Candidate {
    Held,
    BytesOnly,
    ReselectAfterClaim,
}

struct Committed<'a, 'b> {
    pending: Pending<'a>,
    packet: &'b Packet,
}

#[derive(Default)]
struct Sink {
    calls: Vec<Packet>,
}
impl Sink {
    fn receive(&mut self, p: &Packet) {
        self.calls.push(Packet {
            identity: p.identity,
            bytes: p.bytes.clone(),
        });
    }
}

impl Committed<'_, '_> {
    // Consuming transfer. This takes no replacement input or ID.
    fn pass(mut self, sink: &mut Sink) -> Vec<(Stamp, Effect)> {
        assert_eq!(self.pending.ask(Forward(0)), Accepted);
        sink.receive(self.packet);
        self.pending.finish()
    }
}

fn simulate(
    start: &Packet,
    current: &Packet,
    later: &Packet,
    mode: Candidate,
    rule: Forwarding,
) -> (Vec<Packet>, usize) {
    let frozen = start.bytes.clone();
    let mut q = Pending::new(sample(&frozen), rule, false);
    for cmd in [Write(0), Write(1), Written(1), Reclaim] {
        assert_eq!(q.ask(cmd), Accepted);
    }
    assert_eq!(q.ask(Claim(0)), Wait);
    let mut now = sample(&current.bytes);
    // Rebind at the claim. A different record, lifetime or system-buffer
    // allocation revokes the fixture binding even for identical bytes. The
    // existing Exclude path stops the queue without replying to a stranger.
    if mode != Candidate::BytesOnly && current.identity != start.identity {
        now.bound = None;
    }
    assert!(q.replace(now));
    assert_eq!(q.ask(Written(0)), Accepted);
    let mut sink = Sink::default();
    let history = if q.ask(Claim(0)) == Accepted {
        assert!(!q.replace(sample(&later.bytes)));
        let packet = if mode == Candidate::ReselectAfterClaim {
            later
        } else {
            current
        };
        let send = Committed { pending: q, packet };
        send.pass(&mut sink)
    } else {
        q.ask(Reply(0));
        q.ask(Reply(0));
        q.finish()
    };
    let mut audit = Log::default();
    for &(s, e) in &history {
        audit.record(s, e).unwrap();
    }
    let count = |command, effect| {
        history
            .iter()
            .filter(|&&(s, e)| s == Stamp(1, command) && e == effect)
            .count()
    };
    assert_eq!(count(Forward(0), Accepted), sink.calls.len());
    assert_eq!(count(Claim(0), Accepted), sink.calls.len());
    (sink.calls, count(Reply(0), Local(Cause::PolicyDenied)))
}

#[test]
fn only_the_held_incarnation_and_bytes_may_reach_the_model_recipient() {
    use Candidate::*;
    use Forwarding::*;
    let a = packets();
    let original = &a[0];
    let moved = &a[5];
    let hypothetical = AssumedForOrderTest;
    assert!(inspect(sample(&moved.bytes)).is_ok());
    assert!(inspect(sample(&a[6].bytes)).is_err());
    for (index, offered) in a.iter().enumerate() {
        let (sent, local) = simulate(original, offered, moved, Held, hypothetical);
        match index {
            0 | 1 => assert_eq!(
                (sent.as_slice(), local),
                (std::slice::from_ref(original), 0)
            ),
            2..=4 => assert_eq!((sent.len(), local), (0, 0)), // exclude, no trusted reply
            5 | 6 => assert_eq!((sent.len(), local), (0, 1)),
            _ => unreachable!(),
        }
    }
    assert_eq!(
        simulate(original, original, moved, Held, Unresolved),
        (vec![], 1)
    );
    for other in &a[2..=4] {
        let (sent, local) = simulate(original, other, moved, BytesOnly, hypothetical);
        assert_eq!(local, 0);
        assert_eq!(sent.as_slice(), std::slice::from_ref(other));
        assert_ne!(sent[0].identity, original.identity);
        assert_eq!(sent[0].bytes, original.bytes);
    }
    // Offer the same alternatives after commitment to both versions.
    // Reselecting only when the bytes happen to match is also wrong.
    for other in &a[2..] {
        let (actual, status) = simulate(original, original, other, Held, hypothetical);
        assert_eq!(status, 0);
        assert_eq!(actual.as_slice(), std::slice::from_ref(original));
        let (sent, local) = simulate(original, original, other, ReselectAfterClaim, hypothetical);
        assert_eq!(local, 0);
        assert_eq!(sent.as_slice(), std::slice::from_ref(other));
        assert_ne!(&sent[0], original);
    }
}
