//! ADR-023, one *normalized* parent CREATE. No debugger, disk or ETW access.
//! Verify the custody ledger, live symbols, device map, original stops and
//! one-shot gate externally. Even a complete chain has no veto authority.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Read;

type Check<T> = Result<T, &'static str>;
const BAD: &str = "D01_PARENT_CREATE";
const LIMIT: u64 = 131072;
const REQUEST: u64 = 0xc000_0000;
const MAPPED: u32 = 0x0012_019f; // FILE_GENERIC_READ | FILE_GENERIC_WRITE
const PENDING: u32 = 0x103;
fn need(ok: bool) -> Check<()> {
    ok.then_some(()).ok_or(BAD)
}

#[derive(Deserialize, Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Layer {
    Filesystem,
    Candidate,
    Disk,
}
#[derive(Deserialize, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Object,
    Device,
    Filesystem,
    Share,
}
#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Delivery {
    FromManager,
    PrefixUnknown,
}

// Every label is local to one lifetime. No pointer, name or symbol in output.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    schema: u32,
    scope: [u64; 8],
    guard: u64,
    devices: Vec<(u64, u64, Layer, u64)>,
    p04: [u64; 4],
    sites: Vec<(u64, Decision, u64)>,
    delivery: Delivery,
    events: Vec<(u32, u32, Event)>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Event {
    Issue(u64, u64, u64, u32, u32, u32),
    Bind(u64, u64, u64, u32, u32, u32),
    Check(Decision, u64, u64, u64, u32, u32, u32, u32, u32),
    Send(u64, u64, u64, u64, u8, u32, u64),
    Enter(u64, u64, u64, u64, u8, u32),
    Consume(u64, u64, u64, u32, u64),
    Unwind(u64, u64, u64, u32),
    Terminal(u64, u64, u32, u64),
    DispatchReturn(u64, u32),
    SysReturn(u64, u64, u64, u32, u64),
    HeldFile(u64, u64, u64, u64, u64),
    Closed(u64, u64, u64, u64),
}

pub(super) fn inspect(input: impl Read) -> Check<Value> {
    let mut bytes = Vec::new();
    input
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| BAD)?;
    need(bytes.len() > 160 && bytes.len() <= LIMIT as usize)?;
    let (raw, doc) = bytes.split_at(160);
    let mut words = [0u64; 20];
    for (word, chunk) in words.iter_mut().zip(raw.as_chunks::<8>().0) {
        *word = u64::from_le_bytes(*chunk);
    }
    let trace: Trace = serde_json::from_slice(doc).map_err(|_| BAD)?;
    let [
        version,
        lo,
        hi,
        boot,
        generation,
        target,
        pid,
        tid,
        operation,
        desired,
        share,
        how,
        flags,
        begin,
        returned,
        handle,
        mask,
        observed,
        ack,
        closed,
    ] = words;
    need(
        version == 1
            && trace.schema == 1
            && trace.scope == words[1..9]
            && (lo | hi) != 0
            && boot != 0
            && generation != 0
            && target != 0
            && operation == 1
            && (1..=u64::from(u32::MAX)).contains(&pid)
            && (1..=u64::from(u32::MAX)).contains(&tid)
            && (desired, share, how, flags) == (REQUEST, 3, 3, 0x2000_0000)
            && handle != 0
            && handle != u64::MAX
            && mask <= u64::from(u32::MAX)
            && mask & 3 == 3
            && begin > 0
            && begin < returned
            && returned <= observed
            && observed < ack
            && ack < closed,
    )?;
    need(
        (1..=64).contains(&trace.devices.len())
            && trace.guard != 0
            && trace
                .devices
                .iter()
                .filter(|x| x.2 == Layer::Candidate)
                .count()
                == 1,
    )?;
    for (i, &(node, unit, _, entry)) in trace.devices.iter().enumerate() {
        need(
            node != 0
                && unit == target
                && entry != 0
                && !trace.devices[..i].iter().any(|x| x.0 == node),
        )?;
    }
    // Independent pre-open binding to the held image + map. P04 is unarmed.
    // P04Dispatch forwards a successful target CREATE, with a fresh stack
    // location and P04BeforeBeginCompletion set for this exact lower device.
    let [candidate, dispatch, lower, callback_site] = trace.p04;
    need(
        trace
            .devices
            .contains(&(candidate, target, Layer::Candidate, dispatch))
            && trace
                .devices
                .iter()
                .any(|x| x.0 == lower && x.2 == Layer::Disk)
            && callback_site != 0
            && !trace
                .devices
                .iter()
                .any(|x| x.3 == callback_site || (x.0 != candidate && x.3 == dispatch)),
    )?;
    need(trace.sites.len() <= 64)?;
    for (i, &(site, _, receiver)) in trace.sites.iter().enumerate() {
        need(
            site != 0
                && !trace.sites[..i].iter().any(|x| x.0 == site)
                && (receiver == 0 || trace.devices.iter().any(|x| x.0 == receiver)),
        )?;
    }
    let rows = &trace.events;
    need(
        (9..=512).contains(&rows.len())
            && rows
                .iter()
                .enumerate()
                .all(|(i, (n, t, _))| *n as usize == i + 1 && *t != 0),
    )?;
    let (_, origin, Event::Issue(caller, slot, rights, 3, 3, 0x2000_0000)) = rows[0] else {
        return Err(BAD);
    };
    let (_, creator, Event::Bind(irp, file, access, original, mut prior, mut remaining)) = rows[1]
    else {
        return Err(BAD);
    };
    need(
        caller == pid
            && u64::from(origin) == tid
            && creator == origin
            && slot != 0
            && rights == desired
            && irp != 0
            && file != 0
            && file != trace.guard
            && ((access == 0 && (original | prior | remaining) == 0)
                || (access != 0
                    && (u64::from(original) == REQUEST || original == MAPPED)
                    && (prior | remaining) & !MAPPED == 0
                    && u64::from(prior) & !mask == 0
                    && (prior | remaining) & 3 == 3
                    && prior & remaining == 0)),
    )?;
    let n = rows.len();
    let (_, ret, Event::SysReturn(process, out, h, 0, 1)) = rows[n - 3] else {
        return Err(BAD);
    };
    let (_, _, Event::HeldFile(owner, held, linked, granted, stamp)) = rows[n - 2] else {
        return Err(BAD);
    };
    let (_, closer, Event::Closed(proc, released, confirm, done)) = rows[n - 1] else {
        return Err(BAD);
    };
    need(
        ret == origin
            && closer == origin
            && [process, owner, proc] == [pid; 3]
            && out == slot
            && [h, held, released] == [handle; 3]
            && linked == file
            && granted == mask
            && [stamp, confirm, done] == [observed, ack, closed],
    )?;

    // Keep dispatch frames separate from completion order. The IRP may
    // already have been released when a synchronous dispatch returns.
    let mut path = Vec::new();
    let mut nodes = Vec::new();
    let mut stack = Vec::new();
    let mut send = None;
    let mut slots = Vec::new();
    let mut changes = Vec::new();
    let mut consumed = false;
    let mut completion_thread = 0;
    let mut lower_status = None;
    let mut complete = false;
    let mut unwound = 0;
    let mut pending = 0;
    let mut decisions = Vec::new();
    let mut before = None;
    for &(_, thread, event) in &rows[2..n - 3] {
        if send.is_some() && !matches!(event, Event::Enter(..)) {
            return Err(BAD);
        }
        match event {
            Event::Check(kind, site, fo, state, was, left, now, rest, 0) => {
                need(
                    !complete
                        && !consumed
                        && fo == file
                        && state != 0
                        && state == access
                        && site != 0
                        && was == prior
                        && left == remaining
                        && now & was == was
                        && left & rest == rest
                        && (now ^ was) == (rest ^ left)
                        && now & rest == 0
                        && u64::from(now) & !mask == 0,
                )?;
                let owner = nodes.last().copied().unwrap_or(0);
                need(
                    owner != candidate
                        && trace.sites.contains(&(site, kind, owner))
                        && thread == origin
                        && (nodes.is_empty() || stack.last() == Some(&(owner, thread))),
                )?;
                let when = if path.contains(&Layer::Candidate) {
                    "later"
                } else if trace.delivery == Delivery::FromManager {
                    "earlier"
                } else {
                    "unknown"
                };
                changes.push((kind, when, now ^ was));
                if kind == Decision::Share {
                    need(was == now && left == rest)?;
                } else if !path.contains(&Layer::Candidate) {
                    before = Some(before.unwrap_or(0) | (now ^ was));
                }
                if kind == Decision::Filesystem {
                    need(path.last() == Some(&Layer::Filesystem))?;
                }
                decisions.push(kind);
                prior = now;
                remaining = rest;
            }
            Event::Send(from, to, request, fo, 0, stack_id, completion) => {
                need(!consumed && (request, fo) == (irp, file) && !nodes.contains(&to))?;
                if from == candidate {
                    need(to == lower && completion == callback_site)?;
                } else {
                    need(completion != callback_site)?;
                }
                if nodes.is_empty() {
                    need(from == 0 && thread == origin)?;
                } else {
                    need(nodes.last() == Some(&from) && stack.last() == Some(&(from, thread)))?;
                }
                // Only distinct, witnessed frames. Reused/skipped stack locations
                // need a different receipt, not a manufactured unwind.
                need(stack_id != 0 && !slots.iter().any(|&(id, _)| id == stack_id))?;
                slots.push((stack_id, completion));
                send = Some((to, thread, stack_id));
            }
            Event::Enter(node, site, request, fo, 0, stack_id) => {
                need(
                    send.take() == Some((node, thread, stack_id)) && (request, fo) == (irp, file),
                )?;
                let receiver = trace
                    .devices
                    .iter()
                    .find(|x| x.0 == node && x.3 == site)
                    .ok_or(BAD)?;
                nodes.push(node);
                path.push(receiver.2);
                stack.push((node, thread));
            }
            Event::DispatchReturn(node, status) => {
                need(stack.pop() == Some((node, thread)))?;
                if node == lower {
                    lower_status = Some(status);
                }
                if node == candidate {
                    need(lower_status == Some(status))?;
                }
                if status == PENDING {
                    pending += 1;
                } else {
                    need(complete && status == 0)?;
                }
            }
            Event::Consume(node, request, fo, 0, 1) => {
                need(node != candidate)?;
                need(!consumed && nodes.last() == Some(&node) && (request, fo) == (irp, file))?;
                need(thread == origin || pending > 0)?;
                completion_thread = thread;
                consumed = true;
            }
            // Third field is the witnessed completion site, or zero for an
            // explicitly inspected frame without a callback (never unknown).
            Event::Unwind(node, request, callback, 0) => {
                need(
                    consumed
                        && !complete
                        && thread == completion_thread
                        && request == irp
                        && nodes.iter().rev().nth(unwound) == Some(&node)
                        && slots
                            .iter()
                            .rev()
                            .nth(unwound)
                            .is_some_and(|x| x.1 == callback),
                )?;
                unwound += 1;
            }
            Event::Terminal(request, fo, 0, 1) => {
                need(thread == completion_thread)?;
                need(
                    !complete && consumed && unwound == nodes.len() && (request, fo) == (irp, file),
                )?;
                complete = true;
            }
            _ => return Err(BAD),
        }
    }
    need(complete && stack.is_empty() && send.is_none())?;
    let first = trace.delivery == Delivery::FromManager;
    let seen = path.contains(&Layer::Candidate);
    if !seen && first {
        for (_, position, _) in &mut changes {
            *position = "not_applicable";
        }
    }
    let conclusion = if seen {
        "observed"
    } else if first {
        "outside_this_create"
    } else {
        "unknown"
    };
    Ok(json!({
      "first": if first {path.first()}else{None},
      "path":path,"candidate":conclusion,"decision_sites":decisions,
      "access_changes":changes,
      "added_before_candidate":if first && seen {before}else{None},
      "pending_returns":pending,"terminal_success":true,
      "handle_bound":true,"actual_rw":true,"first_effect":null,"can_veto":null,"qualified":false
    }))
}

#[cfg(test)]
#[path = "parent_tests.rs"]
mod tests;
