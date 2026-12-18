//! Replay only the receipts from the local Windows pipe experiment. The
//! memory used to issue the source request is not an SSD lease.
use super::*;

const RECEIPT: &str = include_str!("../../../../../experiments/d01-ntfs-veto/source_owner.txt");
const READ: Child = Source(9);
const SENDER: u8 = 41;

// Ask what one step would do without committing a probe. The history
// monitor receives the original earlier actions, never the gate fields.
fn allowed(prefix: &[Action], attempt: Action) -> bool {
    let mut steps = prefix.to_vec();
    steps.push(attempt);
    let observed = drive(Fault::None, &steps);
    let yes = observed.last().unwrap().1 == Accepted;
    check(observed).unwrap();
    yes
}

fn project(text: &str, track_producer: bool) -> Result<(), &'static str> {
    let mut lines = text.lines();
    for case in [
        "withdraw",
        "packet-first",
        "producer-first",
        "cancel",
        "warm",
    ] {
        if lines.next() != Some(&format!("case {case}")[..]) || lines.next() != Some("reserve 1 9")
        {
            return Err("owner");
        }
        let mut steps = vec![PriorSend, PriorDone, Admit(READ), Reserve(READ)];
        let mut schedule = vec![];
        if case != "withdraw" {
            schedule.extend(["pending 997", "empty 258"]);
        }
        if case != "warm" {
            schedule.push("stop");
        }
        match case {
            "withdraw" => schedule.extend(["unsent", "producer"]),
            "packet-first" => schedule.extend(["packet 0 4096", "producer"]),
            "cancel" => schedule.extend(["producer", "cancel-request", "packet 995 0"]),
            _ => schedule.extend(["producer", "packet 0 4096"]),
        }
        if !matches!(case, "warm" | "cancel") {
            schedule.extend(["claim", "lower"]);
        }
        let mut producer_returned = false;
        let mut settled = false;
        for event in schedule {
            if lines.next() != Some(event) {
                return Err("receipt");
            }
            match event {
                "pending 997" => {
                    steps.push(Send(READ));
                    continue;
                }
                "empty 258" => continue,
                "stop" => {
                    steps.push(Hold);
                    // At this cut, the publishing thread still holds the
                    // request. This reason is independent of child status.
                    if track_producer {
                        steps.push(Block(SENDER));
                    }
                    steps.push(Reclaim); // no SSD lease on Source
                }
                "unsent" => {
                    steps.push(Withdraw(READ));
                    settled = true;
                }
                "producer" => {
                    producer_returned = true;
                    if track_producer && case != "warm" {
                        steps.push(Clear(SENDER));
                    }
                }
                "cancel-request" => steps.push(CancelIo(READ)),
                // The single-cut fixture only accepts successful child
                // terminals. An abort releases Windows memory but never
                // supplies a value or licenses a change in this projection.
                "packet 995 0" => settled = true,
                "packet 0 4096" => {
                    settled = true;
                    steps.push(Terminal(READ));
                }
                "claim" => steps.extend([Claim, Forward]),
                "lower" => steps.push(Lower(Status::Applied)),
                _ => unreachable!(),
            }
            let reusable = producer_returned && settled;
            let store = allowed(&steps, Reserve(Store(9)));
            let claim = allowed(&steps, Claim);
            let flush = allowed(&steps, Flush);
            let expected = format!(
                "probe {} {} {} {}",
                u8::from(reusable),
                u8::from(store),
                u8::from(claim),
                u8::from(flush)
            );
            if lines.next() != Some(expected.as_str()) {
                return Err("decision");
            }
        }
        let expected = match case {
            "withdraw" => "end 0 0 0",
            "warm" => "end 1 1 4096",
            _ => "end 1 1 0",
        };
        if lines.next() != Some(expected) {
            return Err("delivery");
        }
        let values = drive(Fault::None, &steps);
        if values.iter().any(|(_, r)| *r != Accepted) {
            return Err("progress");
        }
        check(values).unwrap();
    }
    if lines.next().is_some() {
        return Err("extra");
    }
    Ok(())
}

#[test]
fn completed_source_and_returned_send_reference_are_independent() {
    let text = RECEIPT.replace("\r\n", "\n");
    assert_eq!(project(&text, true), Ok(()));
    // Without the extra reason, even a correct child monitor would accept
    // Claim after withdrawal or terminal while the sending thread still
    // holds the record. Demonstrate that precise prefix for both cases.
    for actions in [
        &[Hold, Reclaim, Withdraw(READ)][..],
        &[Send(READ), Hold, Reclaim, Terminal(READ)][..],
    ] {
        let mut prefix = vec![PriorSend, PriorDone, Admit(READ), Reserve(READ)];
        prefix.extend_from_slice(actions);
        assert!(allowed(&prefix, Claim));
        prefix.insert(
            prefix.iter().position(|a| *a == Hold).unwrap() + 1,
            Block(SENDER),
        );
        assert!(!allowed(&prefix, Claim));
        prefix.push(Clear(SENDER));
        assert!(allowed(&prefix, Claim));
    }
    assert_eq!(project(&text, false), Err("decision"));
    for (bad, expected) in [
        (
            text.replacen(
                "packet 0 4096\nprobe 0 0 0 0",
                "packet 0 4096\nprobe 1 0 1 0",
                1,
            ),
            "decision",
        ),
        (
            text.replacen("producer\nprobe 0 0 0 0", "producer\nprobe 1 0 1 0", 1),
            "decision",
        ),
        (
            text.replace(
                "cancel-request\nprobe 0 0 0 0",
                "cancel-request\nprobe 1 0 0 0",
            ),
            "decision",
        ),
        (text.replace("packet 995 0", "packet 0 4096"), "receipt"),
        (
            text.replacen("probe 1 0 1 0", "probe 1 1 1 0", 1),
            "decision",
        ),
        (
            text.replacen("claim\nprobe 1 0 0 0", "claim\nprobe 1 0 0 1", 1),
            "decision",
        ),
        (text.replacen("end 1 1 0", "end 1 1 4096", 1), "delivery"),
    ] {
        assert_ne!(bad, text);
        assert_eq!(project(&bad, true), Err(expected));
    }
}
