//! Diagnostics for a sealed issuer interval only. This module cannot
//! return an Attempt, a Chain or a positive attribution decision.
use super::{Attempt, Row, lifetime, module, one};
use serde_json::{Value, json};

fn driver(r: &Row) -> bool {
    matches!(r[0], 34 | 35 | 37 | 52 | 53)
}
fn missing(r: &Row) -> bool {
    r[2..4] == [u64::from(u32::MAX); 2]
}

// Require a single unambiguous *sample* with strictly separated calls,
// a tracked completion between calls and returns and a unique return
// for each match label. A tie between returns leaves their order unknown.
// Nothing here binds the sampled IRP to the application or its IOCTL.
fn bracket(group: &[&Row], bounds: [u64; 2], birth: Option<u64>) -> Option<Value> {
    let request = group.first()?[4];
    if request == 0
        || group.len() > 96
        || group.iter().any(|r| {
            !missing(r) || r[4] != request || r[6] == 0 || r[1] <= bounds[0] || r[1] >= bounds[1]
        })
    {
        return None;
    }
    let ops = |op| group.iter().copied().filter(move |r| r[0] == op);
    let calls: Vec<_> = ops(34).collect();
    let file = calls.first()?[5];
    if file == 0
        || calls.len() > 32
        || calls.len() != ops(35).count()
        || calls
            .iter()
            .any(|r| r[8] != 14 || r[9] != 0 || r[5] != file || matches!(r[7], 2 | 3))
        || !calls.windows(2).all(|w| w[0][1] < w[1][1])
    {
        return None;
    }
    let candidate = one(ops(34).filter(|r| r[7] == 1)).ok()?;
    let completing = one(ops(52)).ok()?;
    let tracked = one(ops(37).filter(|r| r[7] == 2)).ok()?;
    let completed = one(ops(53)).ok()?;
    if candidate[1] >= calls.last()?[1]
        || completing[1] <= calls.last()?[1]
        || completing[6] != completed[6]
        || completing[6] != tracked[6]
        || ops(37).any(|r| {
            r[6] != completing[6]
                || r[1] <= completing[1]
                || r[1] >= completed[1]
                || matches!(r[7], 1 | 3)
        })
    {
        return None;
    }
    let mut earlier = None;
    let mut ties = false;
    for c in &calls {
        if c[6] == completing[6] || ops(34).filter(|r| r[6] == c[6]).count() != 1 {
            return None;
        }
        let ret = one(ops(35).filter(|r| r[6] == c[6])).ok()?;
        if ret[1] <= completed[1] || earlier.is_some_and(|t| t < ret[1]) {
            return None;
        }
        ties |= earlier == Some(ret[1]);
        earlier = Some(ret[1]);
    }
    Some(json!({
        "entries":calls.iter().map(|r|module(r[7])).collect::<Vec<_>>(),
        "open_at_p04_entry":calls.iter().filter(|r|r[1]<candidate[1]).map(|r|module(r[7])).collect::<Vec<_>>(),
        "tracked_callback":true,"tied_returns":ties,
        "same_label_as_create":birth.map(|f| f==file),
        "bound_to_issuer_operation":false,
    }))
}

fn sample(rows: &[Row], span: [u64; 2], major: u64, birth: Option<u64>) -> Value {
    let mut counts = [0usize; 4];
    let mut group = Vec::new();
    for r in rows
        .iter()
        .filter(|r| driver(r) && (span[0]..=span[1]).contains(&r[1]))
    {
        if major == 14 && group.len() <= 96 {
            group.push(r);
        }
        if r[1] == span[0] || r[1] == span[1] {
            continue;
        }
        if r[0] == 34 && r[8] == major {
            counts[0] += 1;
            counts[1] += usize::from(missing(r));
            counts[2] += usize::from(r[7] == 1);
        }
        counts[3] += usize::from(r[0] == 37 && r[7] == 2);
    }
    json!({"major_calls":counts[0],"all_ones_sender":counts[1],
        "p04_entries":counts[2],"tracked_callbacks_in_interval":counts[3],
        "bracket":bracket(&group,span,birth)})
}

pub(super) fn describe(rows: &[Row], a: &Attempt, pid: u64, tid: u64, until: u64) -> Value {
    let birth = one(rows
        .iter()
        .filter(|r| r[0] == 64 && r[6] == tid && (a.open[0]..=a.open[1]).contains(&r[1])))
    .ok()
    .filter(|r| {
        r[1] > a.open[0]
            && r[1] < a.open[1]
            && r[2] == pid
            && r[3] == tid
            && r[4] != 0
            && r[5] != 0
            && r[9] == 3
            && r[8] >> 24 == 1
    })
    .map(|r| r[5]);
    let file_sample = birth.is_some_and(|id| {
        lifetime(rows, id, a, until)
            && rows
                .iter()
                .filter(|r| {
                    matches!(r[0], 65 | 66) && r[5] == id && (a.open[0]..=until).contains(&r[1])
                })
                .all(|r| r[2] == pid && r[3] == tid && r[6] == tid && r[1] < a.released)
    });
    json!({"bound_to_issuer_operation":false,"file_cleanup_close_sample":file_sample,
        "create":sample(rows,a.open,0,birth),"query":sample(rows,a.query,14,birth)})
}
