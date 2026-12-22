//! #113: one bounded admission cut. Only test code, outside trace v1.
mod gate;
mod oracle;
mod windows_source;

use self::gate::{Fault, Gate};
use self::oracle::{History, Violation};
use Action::*;
use Child::*;
use Effect::*;

// A fill ID owns a source read, then at most one SSD write.
// A request ID is never reused (even across cold re-entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Child {
    Source(u8),
    Store(u8),
    Hit(u8),
}

impl Child {
    fn id(self) -> u8 {
        match self {
            Hit(id) | Source(id) | Store(id) => id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    Cancel,
    Deadline,
    ServiceExit,
    CacheFault,
    NoCapacity,
    SyncFailed,
    PolicyDenied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Applied,
    PartialError,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Admit(Child),
    Revoke(u8),
    Reserve(Child),
    Send(Child),
    Withdraw(Child),
    CancelIo(Child),
    Terminal(Child),
    Publish(Child),
    PriorSend,
    PriorDone,
    Hold, // close the session and queue a change followed by a dependent FLUSH
    Block(u8),
    Clear(u8),
    Interrupt(Cause),
    Reclaim,
    Claim,
    Forward,
    Lower(Status),
    Reply,
    Flush,
    Flushed,
    Reopen(bool), // external revalidation result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    Wait,
    Accepted,
    Local(Cause),
    Returned(Status),
}
fn drive(fault: Fault, steps: &[Action]) -> Vec<(Action, Effect)> {
    let mut gate = Gate::new(fault);
    steps.iter().map(|&a| (a, gate.step(a))).collect()
}

fn check(observations: Vec<(Action, Effect)>) -> Result<History, (usize, Violation)> {
    let mut h = History::default();
    for (i, (step, result)) in observations.into_iter().enumerate() {
        h.observe(step, result).map_err(|v| (i, v))?;
    }
    Ok(h)
}

mod late_source;
mod reversed;

mod delayed;

mod split_publish;

mod returning;

// Diagnostic-only schema checks on public synthetic inputs.
#[test]
fn distinct_probe_schemas196() {
    let normal = windows_source::RECEIPT.replace("\r\n", "\n");
    let late = late_source::LATE.replace("\r\n", "\n");
    let w = |s: &str| windows_source::project(s, true);
    let l = |s: &str| late_source::project_late(s, Fault::None);
    assert_eq!(w(&normal), Ok(()));
    assert_eq!(l(&late), Ok(()));
    assert!(w(&late).is_err());
    assert!(l(&normal).is_err());
    let common = "probe 1 0 0 0";
    let flush = "probe 1 0 0 1";
    assert!(normal.contains(&format!("claim\n{common}\nlower\n{flush}")));
    assert!(late.contains(&format!("producer\n{common}\nend")));
    let changed = normal.replacen(flush, common, 1);
    assert_eq!(w(&changed), Err("decision"));
    assert_eq!(l(&late.replacen(common, flush, 1)), Err("receipt"));
    assert!(w(&normal.replacen(common, flush, 1)).is_err());
    assert!(w(common).is_err() && l(common).is_err());
    println!(
        "two generated schedules accepted for replay; cross-inputs, three bit changes and two isolated rows rejected"
    );
}
