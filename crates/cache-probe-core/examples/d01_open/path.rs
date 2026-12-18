//! Only an observed synchronous nesting is described here. A module
//! assignment does not establish the receiving DEVICE_OBJECT or capability.
use super::{Attempt, Check, Row, need};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[path = "interval.rs"]
mod interval;

const AMBIG: &str = "ambiguous_or_missing_event";

fn one<'a>(mut rows: impl Iterator<Item = &'a Row>) -> Check<&'a Row> {
    let only = rows.next().ok_or(AMBIG)?;
    need(rows.next().is_none(), AMBIG)?;
    Ok(only)
}

fn module(id: u64) -> &'static str {
    match id {
        1 => "p04_dispatch",
        4 => "partmgr",
        5 => "disk",
        6 => "classpnp",
        7 => "storage_port",
        _ => "unresolved",
    }
}

enum Link {
    Open,
    Query(u64),
    DriverOnly,
}
struct Chain {
    irp: u64,
    file: u64,
    order: Vec<u64>,
    observed: bool,
    native_end: bool,
    ancestors: Vec<u64>,
    direct_child: Option<u64>,
    completion_inside: bool,
}
impl Chain {
    fn value(&self) -> Value {
        let entry = self.order.iter().position(|&x| x == 1);
        let nested = self.traced() && self.direct_child.is_some();
        let single =
            matches!(self.order.as_slice(), [4..=7]) && self.native_end && self.completion_inside;
        json!({
            "dispatch_evidence": if nested {"p04_nested_handoff"} else if single {"completion_inside_only_observed_call"} else {"partial"},
            "p04_ancestors": entry.map(|_|self.ancestors.iter().copied().map(module).collect::<Vec<_>>()),
            "p04_direct_child":self.direct_child.map(module),
            "receiver_terminal_proven":false,
            "entries":self.order.iter().copied().map(module).collect::<Vec<_>>(),
            "position": match (entry,self.observed) {
                (None,_)=>"no_candidate_sample",
                (_,false)=>"dispatch_only",
                (Some(0),true)=>"first_observed_call",
                (Some(_),true)=>"observed_after_another_call",
            },
            "p04_tracked_completion":self.observed,
            "operation_end":self.native_end,
        })
    }
    fn traced(&self) -> bool {
        self.observed
            && self.native_end
            && self.order.iter().all(|&x| module(x) != "unresolved")
            && self
                .order
                .iter()
                .position(|&x| x == 1)
                .is_some_and(|i| i + 1 < self.order.len())
    }
}

// Index function calls on one synchronous issuing thread. A temporal
// window alone is insufficient. Require an unambiguous IRP, an object
// label, and call-return nesting for the entire selected IRP lifetime.
fn chain(
    rows: &[Row],
    span: [u64; 2],
    pid: u64,
    tid: u64,
    major: u64,
    binding: Link,
) -> Check<Chain> {
    let [start, end] = span;
    let in_window = |t| start < t && t < end;
    let mut calls = rows.iter().filter(|r| {
        r[0] == 34 && r[2] == pid && r[3] == tid && r[8] == major && (start..=end).contains(&r[1])
    });
    let head = calls.next().ok_or("no_matching_dispatch")?;
    let (irp, file) = (head[4], head[5]);
    need(
        irp != 0 && file != 0 && in_window(head[1]) && head[9] == 0,
        AMBIG,
    )?;
    need(
        calls.all(|r| r[4] == irp && r[5] == file && r[9] == 0 && in_window(r[1])),
        AMBIG,
    )?;
    if let Link::Query(expected) = binding {
        need(file == expected, "different_open")?;
    } else if matches!(binding, Link::Open) {
        // Equality is only a conservative compatibility check on two
        // numbers. The providers may identify different kinds of object.
        let first = one(rows
            .iter()
            .filter(|r| r[0] == 64 && r[6] == tid && (start..=end).contains(&r[1])))?;
        need(
            first[4] == irp
                && first[5] == file
                && first[9] == 3
                && first[8] >> 24 == 1
                && first[1] > start
                && first[1] < head[1],
            "create_not_linked",
        )?;
    }
    let mut order = Vec::new();
    let mut stack = Vec::<(u64, u64)>::new();
    let mut ids = BTreeSet::new();
    let mut candidate_id = None;
    let mut direct_calls = 0;
    let mut ancestors = Vec::new();
    let mut direct_child = None;
    let mut completion_inside = false;
    let mut complete = None;
    let mut returned = false;
    let mut observed = false;
    let mut terminal = false;
    let mut prev = start;
    for r in rows
        .iter()
        .filter(|r| r[0] != 1 && r[4] == irp && (start..=end).contains(&r[1]))
        .filter(|r| !matches!(binding, Link::DriverOnly) || r[0] < 64)
    {
        need(prev < r[1] && r[1] < end, AMBIG)?;
        prev = r[1];
        let id = r[6];
        match r[0] {
            34 => {
                need(
                    r[2] == pid
                        && r[3] == tid
                        && r[5] == file
                        && r[8] == major
                        && r[9] == 0
                        && ids.insert(id)
                        && id != 0
                        && order.len() < 32
                        && (order.is_empty() || !stack.is_empty())
                        && !terminal
                        && !returned
                        && complete.is_none(),
                    "non_unique_call",
                )?;
                if candidate_id.is_some() && stack.last().map(|s| s.0) == candidate_id {
                    direct_calls += 1;
                    direct_child = (direct_calls == 1).then_some(r[7]);
                }
                if r[7] == 1 {
                    need(candidate_id.replace(id).is_none(), "multiple_p04_entries")?;
                    // Do not report a sibling that has already returned as
                    // a dispatch enclosing the candidate.
                    ancestors = stack.iter().map(|s| s.1).collect();
                }
                stack.push((id, r[7]));
                order.push(r[7]);
            }
            35 => need(
                r[2] == pid && r[3] == tid && stack.pop().map(|s| s.0) == Some(id),
                "unmatched_return",
            )?,
            37 => {
                need(
                    complete == Some(id) && id != 0 && !returned && !terminal,
                    "unlinked_completion",
                )?;
                if r[7] == 2 {
                    need(
                        !observed && candidate_id.is_some() && direct_calls == 1,
                        "ambiguous_observed_completion",
                    )?;
                    observed = true;
                } else {
                    need(!matches!(r[7], 1 | 3), "different_p04_callback")?;
                }
            }
            52 => {
                need(
                    !order.is_empty() && id != 0 && complete.replace(id).is_none() && !terminal,
                    "ambiguous_complete_request",
                )?;
                // The bracket says where a completion call was observed.
                // Neither 52 nor 53 says which DO actually consumed it.
                completion_inside = r[2] == pid && r[3] == tid && stack.len() == 1;
            }
            53 => {
                need(
                    !returned && complete == Some(id),
                    "unmatched_complete_request",
                )?;
                completion_inside &= r[2] == pid && r[3] == tid && stack.len() == 1;
                returned = true;
            }
            64 => need(
                major == 0 && r[5] == file && r[6] == tid && order.is_empty(),
                "different_open",
            )?,
            76 => {
                need(
                    complete.is_some() && !terminal && r[8] == 0,
                    "operation_end_disagrees",
                )?;
                terminal = true;
            }
            _ => return Err("concurrent_irp_reuse"),
        }
    }
    need(
        stack.is_empty() && returned && !order.is_empty(),
        "incomplete_call_chain",
    )?;
    need(
        order.iter().filter(|x| **x == 1).count() <= 1,
        "multiple_p04_entries",
    )?;
    // A later sibling in the flat stream is not P04's lower call.
    need(
        !observed || direct_calls == 1,
        "missing_or_duplicated_handoff",
    )?;
    Ok(Chain {
        irp,
        file,
        order,
        observed,
        native_end: terminal,
        ancestors,
        direct_child,
        completion_inside,
    })
}
fn lifetime(rows: &[Row], f: u64, a: &Attempt, until: u64) -> bool {
    let mut life = rows
        .iter()
        .filter(|r| matches!(r[0], 64..=66) && r[5] == f && r[1] >= a.open[0] && r[1] <= until);
    match (life.next(), life.next(), life.next(), life.next()) {
        (Some(birth), Some(cleanup), Some(close), None) => {
            birth[0] == 64
                && cleanup[0] == 65
                && close[0] == 66
                && a.last_close < cleanup[1]
                && cleanup[1] < a.released
                && cleanup[1] < close[1]
                && close[1] < until
                && cleanup[4] != 0
                && close[4] != 0
        }
        _ => false,
    }
}
// These are raw interval counts, not matched operations. Keep them even
// when there was no FileIo event or an unsupported dispatch representation.
fn show(r: &Check<Chain>, rows: &[Row], span: [u64; 2], pid: u64, tid: u64, major: u64) -> Value {
    let mut view = match r {
        Ok(c) => c.value(),
        Err(e) => json!({"position":"unknown","dispatch_evidence":"partial",
                          "receiver_terminal_proven":false,"reason":e}),
    };
    let mut counts = [0u32; 3];
    for row in rows.iter().filter(|e| span[0] < e[1] && e[1] < span[1]) {
        if row[0] == 34 && row[2] == pid && row[3] == tid && row[8] == major {
            counts[0] += 1;
            counts[1] += u32::from(row[7] == 1);
        }
        counts[2] += u32::from(row[0] == 64 && row[6] == tid);
    }
    view["window_samples"] = json!({"calls_on_thread":counts[0],
        "p04_shared_entry_on_thread":counts[1],"file_create_on_thread":counts[2]});
    view
}

// A second, explicitly non-attributing view. FileIo.IrpPtr need not
// designate the object behind DiskIo.Irp. Raw-disk operations need not
// generate FileIo activity at all. This never enriches the strict join.
fn window_only(rows: &[Row], a: &Attempt, pid: u64, tid: u64) -> Value {
    fn describe(c: &Check<Chain>) -> Value {
        match c {
            Ok(d) => json!({
                "entries":d.order.iter().copied().map(module).collect::<Vec<_>>(),
                "active_ancestors":d.order.contains(&1).then(||d.ancestors.iter().copied().map(module).collect::<Vec<_>>()),
                "next_observed":d.direct_child.map(module),
                "tracked_callback":d.observed,
                "completion_inside_only_call":d.order.len()==1 && d.completion_inside,
                "bound_to_issuer_operation":false,
            }),
            Err(e) => json!({"reason":e,"bound_to_issuer_operation":false}),
        }
    }
    let create = chain(rows, a.open, pid, tid, 0, Link::DriverOnly);
    let control = chain(rows, a.query, pid, tid, 14, Link::DriverOnly);
    let same = create
        .as_ref()
        .ok()
        .zip(control.as_ref().ok())
        .map(|(x, y)| x.file == y.file);
    let [start, end] = a.open;
    let birth = one(rows
        .iter()
        .filter(|r| r[0] == 64 && r[6] == tid && (start..=end).contains(&r[1])));
    let file = birth
        .ok()
        .filter(|r| {
            start < r[1] && r[1] < end && r[4] != 0 && r[5] != 0 && r[9] == 3 && r[8] >> 24 == 1
        })
        .map(|r| {
            let last = one(rows
                .iter()
                .filter(|x| x[0] == 76 && x[4] == r[4] && (start..=end).contains(&x[1])));
            json!({
                "same_numeric_request_label":create.as_ref().ok().map(|d| d.irp==r[4]),
                "same_file_label":create.as_ref().ok().map(|d| d.file==r[5]),
                "matching_end":last.is_ok_and(|x| r[1]<x[1] && x[1]<end && x[8]==0),
            })
        });
    json!({"create":describe(&create),"query":describe(&control),
           "same_driver_file_label":same,"file_create":file})
}

pub(super) fn project(issued: &[Attempt], rows: &[Row], pid: u64, tid: u64) -> (Vec<Value>, bool) {
    let mut results = Vec::new();
    let mut joined = true;
    let mut retired = std::collections::BTreeMap::new();
    for (i, a) in issued.iter().enumerate() {
        let create = chain(rows, a.open, pid, tid, 0, Link::Open);
        let query = create
            .as_ref()
            .map_err(|_| "no_open_binding")
            .and_then(|c| chain(rows, a.query, pid, tid, 14, Link::Query(c.file)));
        // A failed or unavailable next entrance also closes this interval.
        // Never erase the last sealed route when step 15 wasn't reached.
        let end = rows
            .iter()
            .find(|r| r[0] == 1 && r[8] == (i + 1) as u64 && r[9] == 16)
            .map_or(0, |r| r[1]);
        let extra = rows
            .iter()
            .filter(|r| {
                r[0] == 37
                    && r[7] == 2
                    && [a.open, a.query]
                        .iter()
                        .any(|span| (span[0]..=span[1]).contains(&r[1]))
            })
            .count()
            .saturating_sub(
                usize::from(create.as_ref().is_ok_and(|c| c.observed))
                    + usize::from(query.as_ref().is_ok_and(|c| c.observed)),
            );
        let mut closed = false;
        if let Ok(c) = &create {
            closed = lifetime(rows, c.file, a, end);
            if retired.insert(c.file, closed) == Some(false) {
                joined = false;
            }
        }
        joined &= closed
            && extra == 0
            && create.as_ref().is_ok_and(Chain::traced)
            && query.as_ref().is_ok_and(Chain::traced);
        results.push(json!({
            "alias":(["numbered_disk","disk_interface","partition_interface"][i]),
            "open_success":true,"actual_number_matches":true,
            "duplicated":a.duplicate,"original_grant_recorded":a.grant.is_some(),
            "copy_grant_recorded":a.copied_grant.is_some(),
            "requested_access":0xc0000000u32,"granted_access":a.grant,"duplicate_granted_access":a.copied_grant,
            "candidate_desired_access":Value::Null,
            "create":show(&create,rows,a.open,pid,tid,0),"query":show(&query,rows,a.query,pid,tid,14),"cleanup_and_close":closed,
            "unassigned_p04_completions_in_calls":extra,
            "window_only":window_only(rows,a,pid,tid),
            "unattributed_intervals":interval::describe(rows,a,pid,tid,end),
            "first_effect":"unknown",
        }));
    }
    (results, joined)
}
