//! Public replay of the expected pipe schedule. Loss of authority is
//! simulated. Interrupt models its effect on a held change, not a real exit.
//! Only the receipt's memory reuse decision is observed, never an SSD lease.
use super::*;

const READ: Child = Source(9);
const SENDER: u8 = 41;

fn violation((_, reason): (usize, Violation)) -> &'static str {
    match reason {
        Violation::ReplyOwner => "abandonment",
        Violation::NoProgress => "missing terminal",
        Violation::LateReservation => "revived fill",
        _ => "other violation",
    }
}

pub(super) fn project_late(text: &str, fault: Fault) -> Result<(), &'static str> {
    let mut rows = text.lines();
    let mut take = |expected: &str| {
        if rows.next() == Some(expected) {
            Ok(())
        } else {
            Err("receipt")
        }
    };
    for line in [
        "case late-cancel",
        "reserve 1 9",
        "pending 997",
        "empty 258",
        "stop",
    ] {
        take(line)?;
    }
    let mut steps = vec![
        PriorSend,
        PriorDone,
        Admit(READ),
        Reserve(READ),
        Send(READ),
        Hold,
        Block(SENDER),
        Reclaim,
    ];
    for cut in 0..4 {
        match cut {
            0 => {}
            1 => {
                take("owner-lost")?;
                take("event")?;
                take("not-found 1168")?;
                // CancelIo is the attempt. Neither the event nor 1168 retires READ.
                steps.extend([Interrupt(Cause::ServiceExit), CancelIo(READ)]);
            }
            2 => {
                take("packet 0 4096")?;
                steps.push(Terminal(READ));
            }
            3 => {
                take("producer")?;
                steps.push(Clear(SENDER));
            }
            _ => unreachable!(),
        }
        let observed = drive(fault, &steps);
        let history = check(observed.clone()).map_err(violation)?;
        for (action, effect) in &observed {
            let expected = if *action == Interrupt(Cause::ServiceExit) {
                Local(Cause::ServiceExit)
            } else {
                Accepted
            };
            if *effect != expected {
                return Err("transition");
            }
        }
        let reusable = reusable(&history);
        // Probe on fresh replays so a hypothetical acceptance never mutates the receipt.
        for attempt in [Reserve(Store(9)), Claim, Forward, Publish(READ)] {
            steps.push(attempt);
            let probe = drive(fault, &steps);
            steps.pop();
            let denied = probe.last() == Some(&(attempt, Wait));
            check(probe).map_err(violation)?;
            if !denied {
                return Err("unexpected permission");
            }
        }
        // The generator reports job.lower (a simulated decision; no storage dispatch).
        take(if reusable {
            "probe 1 0 0 0"
        } else {
            "probe 0 0 0 0"
        })?;
    }
    take("end 1 1 0")?;
    if rows.next().is_some() {
        return Err("extra");
    }
    Ok(())
}

#[test]
fn bad_candidates_fail_on_the_unmodified_receipt() {
    assert_eq!(project_late(LATE, Fault::IgnoreExit), Err("abandonment"));
    assert_eq!(
        project_late(LATE, Fault::CancelIsTerminal),
        Err("missing terminal")
    );
    assert_eq!(project_late(LATE, Fault::ReviveSource), Err("revived fill"));
}

pub(super) const LATE: &str = include_str!("../../target/public-inputs/late_source.txt");

#[test]
fn late_cancel_receipt_requires_both_owners_and_no_publication() {
    let text = LATE.replace("\r\n", "\n");
    assert_eq!(project_late(&text, Fault::None), Ok(()));
    for (from, to) in [
        ("not-found 1168\nprobe 0", "not-found 1168\nprobe 1"),
        ("packet 0 4096\nprobe 0", "packet 0 4096\nprobe 1"),
        ("producer\nprobe 1 0 0 0", "producer\nprobe 1 0 1 0"),
        ("producer\nprobe 1 0 0 0", "producer\nprobe 1 1 0 0"),
        ("end 1 1 0", "end 1 1 4096"),
        ("reserve 1 9", "reserve 2 9"),
        ("packet 0 4096", "packet 995 0"),
        (
            "packet 0 4096\nprobe 0 0 0 0\nproducer",
            "producer\nprobe 0 0 0 0\npacket 0 4096",
        ),
    ] {
        let bad = text.replace(from, to);
        assert_ne!(bad, text);
        assert!(project_late(&bad, Fault::None).is_err(), "{from}");
    }
    let rows: Vec<_> = text.lines().collect();
    for i in 0..rows.len() {
        let mut bad = rows.clone();
        bad.remove(i);
        assert!(project_late(&bad.join("\n"), Fault::None).is_err());
        bad.insert(i, rows[i]);
        bad.insert(i, rows[i]);
        assert!(project_late(&bad.join("\n"), Fault::None).is_err());
    }
}

pub(super) fn reusable(history: &History) -> bool {
    history.live().next().is_none() && history.0.contains(&(Clear(SENDER), Accepted))
}
