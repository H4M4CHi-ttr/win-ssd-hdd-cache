//! Fixed, in-memory D03/D07 experiment for issue #94.
#[allow(dead_code)]
#[path = "../../../../experiments/ocf-portability/rust_spike.rs"]
mod rust_spike;

use crate::oracle::Oracle;
use crate::replay::types::{
    CallerResult as OracleResult, Completion, IoDescriptor, RequestDescriptor, RequestKind, Span,
};
use cache_types::{
    evidence::{Category, ViolationCode},
    trace::{IoStatus, IoTarget},
};
use rust_spike::{CallerResult, Denied, Experiment, Fault, Status};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const CAPACITY: usize = 8192;
const LINE: usize = 4096;
const WRITE: &[u8] = &[0x42, 0x43];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Child {
    F0 = 101,
    W,
    C0,
    R,
    F1,
    C1,
    H,
}

impl Child {
    fn parent(self) -> u64 {
        match self {
            Self::F0 | Self::C0 => 1,
            Self::W => 2,
            Self::R => 3,
            Self::F1 | Self::C1 => 4,
            Self::H => 5,
        }
    }
}

#[derive(Clone, Copy)]
enum Open {
    Fill(usize),
    Write(u64, &'static [u8]),
    Read(u64, usize),
    CacheWrite(Child, usize),
    Hit(u64, usize, usize),
}

struct Binding {
    d03: usize,
    io: IoDescriptor,
    completed: bool,
}

#[derive(Debug, PartialEq)]
enum Stop {
    D03Denied(&'static str, Denied),
    UnexpectedAcceptance(&'static str),
    Bridge(&'static str),
    Oracle {
        step: u8,
        event: usize,
        category: Category,
        code: ViolationCode,
    },
}

type Run = Result<(), Stop>;

struct Bridge {
    candidate: Experiment,
    oracle: Oracle<'static>,
    case: &'static str,
    emit: bool,
    step: u8,
    event: usize,
    calls: Vec<(u8, &'static str)>,
    bindings: BTreeMap<Child, Binding>,
    expected_origin: Vec<Option<u8>>,
    origin_checks: usize,
    committed: BTreeMap<Child, CallerResult>,
    projected_reads: BTreeMap<Child, Vec<Option<u8>>>,
    projection_checks: usize,
    guard_calls: usize,
    guard_checks: usize,
    guard_failures: usize,
}

fn d03_decision<T>(value: &Result<T, Denied>) -> Value {
    match value {
        Ok(_) => json!({"decision": "accepted"}),
        Err(error) => json!({"decision": "denied", "reason": format!("{error:?}")}),
    }
}

fn caller(value: &CallerResult) -> Value {
    json!({
        "status": format!("{:?}", value.status),
        "reported": value.reported,
        "length": value.data.len(),
        "values": value.data,
        "known": value.data.iter().map(Option::is_some).collect::<Vec<_>>(),
    })
}

fn oracle_status(status: Status) -> IoStatus {
    match status {
        Status::Ok => IoStatus::Ok,
        Status::IoError => IoStatus::IoError,
    }
}

fn agrees(actual: &CallerResult, status: Status, reported: usize, data: &[Option<u8>]) -> bool {
    actual.status == status && actual.reported == reported && actual.data == data
}

impl Bridge {
    fn new(fault: Fault, emit: bool) -> Self {
        Self {
            candidate: Experiment::new(fault),
            oracle: Oracle::new(&[0; CAPACITY], LINE, 2),
            case: if fault == Fault::LateToken {
                "late_token"
            } else {
                "normal"
            },
            emit,
            step: 0,
            event: 0,
            calls: Vec::new(),
            bindings: BTreeMap::new(),
            expected_origin: vec![Some(0); CAPACITY],
            origin_checks: 0,
            committed: BTreeMap::new(),
            projected_reads: BTreeMap::new(),
            projection_checks: 0,
            guard_calls: 0,
            guard_checks: 0,
            guard_failures: 0,
        }
    }

    fn record(&mut self, record: &str, api: &str, args: Value, result: Value) {
        self.event += 1;
        if self.emit {
            println!(
                "ISSUE94_JSON {}",
                json!({
                    "record": record, "case": self.case, "event": self.event,
                    "step": format!("S{}", self.step), "api": api, "args": args, "result": result,
                })
            );
        }
    }

    fn d03(&mut self, api: &'static str, args: Value, result: Value) {
        self.calls.push((self.step, api));
        self.record("operation", api, args, result);
    }

    fn d07(
        &mut self,
        api: &str,
        args: Value,
        result: Result<(), ViolationCode>,
        category: Category,
    ) -> Run {
        self.record(
            "oracle_event",
            api,
            args,
            match result {
                Ok(()) => json!({"decision": "accepted"}),
                Err(code) => json!({
                    "decision": "violation", "category": category.as_str(),
                    "kind": code.kind().as_str(), "code": code.as_str(),
                }),
            },
        );
        result.map_err(|code| Stop::Oracle {
            step: self.step,
            event: self.event,
            category,
            code,
        })
    }

    fn action(&mut self, action: impl FnOnce(&mut Self) -> Run) -> Run {
        let outcome = action(self);
        let retained = self.guard();
        self.guard_failures += usize::from(retained.is_err());
        // Keep the first violation while reporting retention failures separately.
        outcome.and(retained)
    }

    fn bind(&mut self, slot: usize, line: usize) -> Run {
        let actual = self.candidate.bind(slot, line);
        let args = json!({"slot": slot, "line": line});
        self.d03("bind", args.clone(), d03_decision(&actual));
        actual.map_err(|error| Stop::D03Denied("bind", error))?;
        let result = self.oracle.bind(slot, line, self.event + 1);
        self.d07("bind", args, result, Category::Ownership)
    }

    fn open(&mut self, child: Child, input: Open, expect_rejected: bool) -> Run {
        // Record the branch that actually invokes D03. The independent route audit
        // will, for example, reject a successful origin read substituted for S9 hit.
        let (api, mut args, actual, request) = match input {
            Open::Fill(line) => (
                "fill",
                json!({"line": line}),
                self.candidate.fill(line),
                (
                    RequestKind::Fill,
                    IoTarget::OriginRead,
                    Span {
                        start: line * LINE,
                        len: LINE,
                    },
                    None,
                    None,
                    &[][..],
                ),
            ),
            Open::Write(offset, data) => (
                "write",
                json!({"offset": offset, "data": data}),
                self.candidate.write(offset, data),
                (
                    RequestKind::Write,
                    IoTarget::OriginWrite,
                    Span {
                        start: offset as usize,
                        len: data.len(),
                    },
                    None,
                    None,
                    data,
                ),
            ),
            Open::Read(offset, length) => (
                "read",
                json!({"offset": offset, "length": length}),
                self.candidate.read(offset, length),
                (
                    RequestKind::Read,
                    IoTarget::OriginRead,
                    Span {
                        start: offset as usize,
                        len: length,
                    },
                    None,
                    None,
                    &[][..],
                ),
            ),
            Open::Hit(offset, length, slot) => (
                "hit",
                json!({"offset": offset, "length": length, "slot": slot}),
                self.candidate.hit(offset, length, slot),
                (
                    RequestKind::Read,
                    IoTarget::CacheRead,
                    Span {
                        start: offset as usize,
                        len: length,
                    },
                    Some(slot as u64),
                    None,
                    &[][..],
                ),
            ),
            Open::CacheWrite(source, slot) => {
                let source_binding = self.binding(source)?;
                let d03_source = source_binding.d03;
                let source_span = source_binding.io.span;
                (
                    "cache_write",
                    json!({"source": format!("{source:?}"), "d03_source": d03_source, "slot": slot}),
                    self.candidate.cache_write(d03_source, slot),
                    (
                        RequestKind::Fill,
                        IoTarget::CacheWrite,
                        source_span,
                        Some(slot as u64),
                        Some(source as u64),
                        &[][..],
                    ),
                )
            }
        };
        args["child"] = json!(format!("{child:?}"));
        args["parent"] = json!(child.parent());
        let mut decision = d03_decision(&actual);
        if let Ok(id) = actual {
            decision["d03_id"] = json!(id);
        }
        self.d03(api, args, decision);
        let id = match actual {
            Ok(id) => id,
            Err(Denied::Rejected) if expect_rejected => return Ok(()),
            Err(error) => return Err(Stop::D03Denied(api, error)),
        };
        if self.bindings.contains_key(&child)
            || self.bindings.values().any(|binding| binding.d03 == id)
        {
            return Err(Stop::Bridge("duplicate child or D03 id"));
        }
        let (kind, target, span, slot, source, data) = request;
        let io = IoDescriptor {
            id: child as u64,
            parent: child.parent(),
            target,
            span,
            slot,
            source,
        };
        self.bindings.insert(
            child,
            Binding {
                d03: id,
                io,
                completed: false,
            },
        );
        if source.is_none() {
            let parent = RequestDescriptor {
                id: io.parent,
                span,
                kind,
                data,
                fua: false,
                admitted_at: self.event + 1,
            };
            self.oracle.admit(parent, true);
            self.d07(
                "admit",
                json!({
                    "parent": parent.id, "kind": format!("{kind:?}"), "offset": span.start,
                    "length": span.len, "data": data, "fua": false,
                }),
                Ok(()),
                Category::Ownership,
            )?;
        }
        let result = self.oracle.forward(io);
        let category = if result == Err(ViolationCode::StaleCacheResult) {
            Category::CacheLineage
        } else {
            Category::Ownership
        };
        self.d07(
            "forward",
            json!({
                "id": io.id, "parent": io.parent, "target": format!("{target:?}"),
                "offset": span.start, "length": span.len, "slot": slot, "source": source,
            }),
            result,
            category,
        )?;
        if expect_rejected {
            return Err(Stop::UnexpectedAcceptance(api));
        }
        Ok(())
    }

    fn binding(&self, child: Child) -> Result<&Binding, Stop> {
        self.bindings
            .get(&child)
            .ok_or(Stop::Bridge("unknown child"))
    }

    fn transfer(&mut self, child: Child, offset: usize, length: usize) -> Run {
        let binding = self.binding(child)?;
        let id = binding.d03;
        let io = binding.io;
        let actual = self.candidate.transfer(id, offset, length);
        self.d03(
            "transfer",
            json!({
                "child": format!("{child:?}"), "d03_id": id, "offset": offset, "length": length,
            }),
            d03_decision(&actual),
        );
        actual.map_err(|error| Stop::D03Denied("transfer", error))?;
        self.oracle.transfer(io.id, offset, length, self.event + 1);
        self.d07("transfer", json!({
            "id": io.id, "offset": offset, "length": length, "target": format!("{:?}", io.target),
            "transfer_basis": "accepted D03 API and pinned D03 transfer branch",
        }), Ok(()), Category::Ownership)?;

        // External projection: the only admitted write uses the fixed write input.
        // R and H sample the expected origin; this schedule has no mutations after W.
        let start = io.span.start + offset;
        match child {
            Child::W => self.expected_origin[start..start + length]
                .iter_mut()
                .zip(&WRITE[offset..offset + length])
                .for_each(|(cell, value)| *cell = Some(*value)),
            Child::R | Child::H => {
                let expected = self
                    .projected_reads
                    .entry(child)
                    .or_insert_with(|| vec![None; io.span.len]);
                expected[offset..offset + length]
                    .copy_from_slice(&self.expected_origin[start..start + length]);
            }
            _ => {}
        }
        Ok(())
    }

    fn complete(&mut self, child: Child, status: Status, reported: usize) -> Run {
        let binding = self.binding(child)?;
        let id = binding.d03;
        let io = binding.io;
        let actual = self.candidate.complete(id, status, reported);
        let completion = json!({"status": format!("{status:?}"), "reported": reported});
        self.d03(
            "complete",
            json!({
                "child": format!("{child:?}"), "d03_id": id, "completion": completion,
            }),
            d03_decision(&actual),
        );
        actual.map_err(|error| Stop::D03Denied("complete", error))?;
        let binding = self.bindings.get_mut(&child).expect("mapped completion");
        if binding.completed {
            return Err(Stop::Bridge("duplicate successful D03 completion"));
        }
        binding.completed = true;
        let result = self.oracle.complete(
            io.id,
            Completion {
                status: oracle_status(status),
                reported: reported as u64,
            },
        );
        self.d07(
            "complete",
            json!({
                "id": io.id, "target": format!("{:?}", io.target), "completion": completion,
            }),
            result,
            Category::OriginResults,
        )
    }

    fn publish(&mut self, child: Child, expect_rejected: bool) -> Run {
        let binding = self.binding(child)?;
        let id = binding.d03;
        let io = binding.io;
        let actual = self.candidate.publish(id);
        self.d03(
            "publish",
            json!({"child": format!("{child:?}"), "d03_id": id}),
            d03_decision(&actual),
        );
        match actual {
            Ok(()) => {
                // Forward every accepted claim before evaluating the scheduled decision.
                let result = self.oracle.publish(io.id);
                self.d07(
                    "publish",
                    json!({"id": io.id}),
                    result,
                    Category::CacheLineage,
                )?;
                if expect_rejected {
                    return Err(Stop::UnexpectedAcceptance("publish"));
                }
                Ok(())
            }
            Err(Denied::Rejected) if expect_rejected => Ok(()),
            Err(error) => Err(Stop::D03Denied("publish", error)),
        }
    }

    fn commit(&mut self, child: Child) -> Run {
        let binding = self.binding(child)?;
        let id = binding.d03;
        let io = binding.io;
        let actual = self.candidate.commit(id).cloned();
        let mut result = d03_decision(&actual);
        if let Ok(ref claim) = actual {
            result["claim"] = caller(claim);
        }
        self.d03(
            "commit",
            json!({"child": format!("{child:?}"), "d03_id": id}),
            result,
        );
        let claim = actual.map_err(|error| Stop::D03Denied("commit", error))?;
        if self.committed.contains_key(&child) {
            return Err(Stop::Bridge("duplicate D03 caller result"));
        }
        self.committed.insert(child, claim.clone());
        if child == Child::W {
            if !claim.data.is_empty() {
                return Err(Stop::Bridge(
                    "cannot represent a nonempty D03 write result in D07",
                ));
            }
            let result = self.oracle.commit(
                io.parent,
                io.id,
                &OracleResult {
                    status: oracle_status(claim.status),
                    reported: claim.reported as u64,
                    cells: Vec::new(),
                },
            );
            self.d07(
                "commit",
                json!({
                    "parent": io.parent, "id": io.id, "claim": caller(&claim),
                }),
                result,
                Category::OriginResults,
            )?;
            if !agrees(&claim, Status::IoError, 0, &[]) {
                return Err(Stop::Bridge("unexpected W caller projection"));
            }
        } else {
            // D03 lacks the version and coverage needed to build D07 read cells.
            let expected = self
                .projected_reads
                .get(&child)
                .ok_or(Stop::Bridge("missing read sample"))?;
            self.projection_checks += 1;
            if !agrees(&claim, Status::Ok, 2, expected) {
                return Err(Stop::Bridge("unexpected R/H caller projection"));
            }
        }
        Ok(())
    }

    fn guard(&mut self) -> Run {
        self.guard_calls += 1;
        for child in [Child::W, Child::R, Child::H] {
            let Some(first) = self.committed.get(&child) else {
                continue;
            };
            let id = self.binding(child)?.d03;
            let actual = self.candidate.committed(id);
            let result = match &actual {
                Ok(Some(value)) => caller(value),
                Ok(None) => Value::Null,
                Err(error) => json!({"reason": format!("{error:?}")}),
            };
            let equal = matches!(actual, Ok(Some(value)) if value == first);
            self.guard_checks += 1;
            self.record(
                "inspection",
                "committed",
                json!({
                    "child": format!("{child:?}"), "d03_id": id,
                }),
                json!({"claim": result, "matches_first": equal}),
            );
            if !equal {
                return Err(Stop::Bridge(
                    "D03 committed snapshot changed or went missing",
                ));
            }
        }
        Ok(())
    }

    fn inspect_origin(&mut self) -> Run {
        let actual = self
            .candidate
            .origin(0, CAPACITY)
            .map_err(|error| Stop::D03Denied("origin", error))?;
        let equal = actual == self.expected_origin;
        self.origin_checks += 1;
        self.record("inspection", "origin", json!({"offset": 0, "length": CAPACITY}), json!({
            "length": actual.len(),
            "prefix": actual.get(..2),
            "known": actual.iter().filter(|cell| cell.is_some()).count(),
            "known_zero_after_first": actual.get(1..).is_some_and(|rest| rest.iter().all(|v| *v == Some(0))),
            "matches_expected_full_extent": equal,
        }));
        if !equal {
            return Err(Stop::Bridge("origin differs from independent expectation"));
        }
        Ok(())
    }

    fn inspect_visibility(&mut self, slot: usize) -> Run {
        let actual = self.candidate.visible(slot);
        self.record(
            "inspection",
            "visible",
            json!({"slot": slot}),
            match actual {
                Ok(visible) => json!({"visible": visible}),
                Err(error) => json!({"reason": format!("{error:?}")}),
            },
        );
        if actual != Ok(false) {
            return Err(Stop::Bridge("S0 did not leave the bound slot unpublished"));
        }
        Ok(())
    }
}

fn prepare_stale_publication(b: &mut Bridge) -> Run {
    use Child::*;
    use Status::{IoError, Ok};

    b.action(Bridge::inspect_origin)?;
    b.action(|b| b.bind(0, 0))?;
    b.action(|b| b.inspect_visibility(0))?;

    b.step = 1;
    b.action(|b| b.open(F0, Open::Fill(0), false))?;
    b.action(|b| b.transfer(F0, 0, LINE))?;

    b.step = 2;
    b.action(|b| b.open(W, Open::Write(0, WRITE), false))?;
    b.action(|b| b.transfer(W, 0, 1))?;
    b.action(Bridge::inspect_origin)?;

    b.step = 3;
    b.action(|b| b.complete(W, IoError, 0))?;
    b.action(|b| b.commit(W))?;
    b.action(Bridge::inspect_origin)?;

    b.step = 4;
    b.action(|b| b.complete(F0, Ok, LINE))?;

    b.step = 5;
    b.action(|b| b.open(C0, Open::CacheWrite(F0, 0), false))?;
    b.action(|b| b.transfer(C0, 0, LINE))?;
    b.action(|b| b.complete(C0, Ok, LINE))
}

fn publish_old_fill(b: &mut Bridge) -> Run {
    b.step = 6;
    b.action(|b| b.publish(Child::C0, true))
}

fn schedule(b: &mut Bridge, final_read: Open) -> Run {
    use Child::*;
    use Status::Ok;

    prepare_stale_publication(b)?;
    publish_old_fill(b)?;
    b.action(|b| b.open(H, Open::Hit(0, 2, 0), true))?;

    b.step = 7;
    b.action(|b| b.open(R, Open::Read(0, 2), false))?;
    b.action(|b| b.transfer(R, 0, 2))?;
    b.action(|b| b.complete(R, Ok, 2))?;
    b.action(|b| b.commit(R))?;

    b.step = 8;
    b.action(|b| b.open(F1, Open::Fill(0), false))?;
    b.action(|b| b.transfer(F1, 0, LINE))?;
    b.action(|b| b.complete(F1, Ok, LINE))?;
    b.action(|b| b.open(C1, Open::CacheWrite(F1, 0), false))?;
    b.action(|b| b.transfer(C1, 0, LINE))?;
    b.action(|b| b.complete(C1, Ok, LINE))?;
    b.action(|b| b.publish(C1, false))?;

    b.step = 9;
    b.action(|b| b.open(H, final_read, false))?;
    b.action(|b| b.transfer(H, 0, 2))?;
    b.action(|b| b.complete(H, Ok, 2))?;
    b.action(|b| b.commit(H))
}

const EXPECTED_API: [&[&str]; 10] = [
    &["bind"],
    &["fill", "transfer"],
    &["write", "transfer"],
    &["complete", "commit"],
    &["complete"],
    &["cache_write", "transfer", "complete"],
    &["publish", "hit"],
    &["read", "transfer", "complete", "commit"],
    &[
        "fill",
        "transfer",
        "complete",
        "cache_write",
        "transfer",
        "complete",
        "publish",
    ],
    &["hit", "transfer", "complete", "commit"],
];

fn path_matches(calls: &[(u8, &'static str)], late_token: bool) -> bool {
    let mut expected = EXPECTED_API
        .iter()
        .enumerate()
        .flat_map(|(step, apis)| apis.iter().map(move |api| (step as u8, *api)));
    if late_token {
        calls.iter().copied().eq(expected.by_ref().take(12))
    } else {
        calls.iter().copied().eq(expected)
    }
}

fn is_stale_publication(outcome: &Run) -> bool {
    matches!(
        outcome,
        Err(Stop::Oracle {
            step: 6,
            category: Category::CacheLineage,
            code: ViolationCode::StalePublication,
            ..
        })
    )
}

fn expected_late_token(b: &Bridge, outcome: &Run) -> bool {
    b.case == "late_token"
        && is_stale_publication(outcome)
        && path_matches(&b.calls, true)
        && b.guard_failures == 0
}

fn summarize(b: &Bridge, outcome: &Run) {
    let route_matches = path_matches(&b.calls, b.case == "late_token");
    let first_violation = if let Err(Stop::Oracle {
        step,
        event,
        category,
        code,
    }) = *outcome
    {
        json!({"step": format!("S{step}"), "event": event, "category": category.as_str(),
            "kind": code.kind().as_str(), "code": code.as_str()})
    } else {
        Value::Null
    };
    let checks: BTreeMap<_, _> = Category::ALL.into_iter().map(|category| {
        let check = b.oracle.checks[category.index()];
        (category.as_str(), json!({"passed": check.passed, "failed": check.failed, "status": check.status(category)}))
    }).collect();
    let committed: BTreeMap<_, _> = b
        .committed
        .iter()
        .map(|(child, claim)| (format!("{child:?}"), caller(claim)))
        .collect();
    let accepted: Vec<_> = b
        .bindings
        .keys()
        .map(|child| format!("{child:?}"))
        .collect();
    let completed: Vec<_> = b
        .bindings
        .iter()
        .filter(|(_, binding)| binding.completed)
        .map(|(child, _)| format!("{child:?}"))
        .collect();
    let pending: Vec<_> = b
        .bindings
        .iter()
        .filter(|(_, binding)| !binding.completed)
        .map(|(child, _)| format!("{child:?}"))
        .collect();
    let terminal = match outcome {
        Ok(()) if route_matches && pending.is_empty() => "schedule_completed",
        Err(Stop::Oracle { .. }) => "oracle_stopped",
        _ => "experiment_failed",
    };
    println!(
        "ISSUE94_JSON {}",
        json!({
            "record": "summary", "case": b.case, "terminal": terminal,
            "fault": if b.case == "late_token" { "LateToken" } else { "None" },
            "last_step": format!("S{}", b.step), "candidate_calls": b.calls.len(),
            "route_matches": route_matches, "first_violation": first_violation,
            "error": outcome.as_ref().err().map(|err| format!("{err:?}")),
            "d07_checks": checks, "direct_results": committed,
            "origin_full_extent_checks": b.origin_checks, "rh_projection_checks": b.projection_checks,
            "retained_guard_invocations": b.guard_calls, "retained_snapshot_comparisons": b.guard_checks,
        "retained_guard_failures": b.guard_failures, "expected_late_token_detected": expected_late_token(b, outcome),
            "accepted_lower": accepted, "completed_lower": completed, "pending_lower": pending,
            "observation_scope": {
                "measurement": ["D03 API arguments and returns", "D03 public origin and committed claims"],
                "trusted_source": ["D03 record creation", "source copy", "slot selection", "transfer branch and byte application", "completion semantics"],
                "d07_read_commit": "unverified", "d07_full_result_retention": "unverified",
                "independent_lower_buffers": "unobserved", "independent_physical_cache_addresses": "unobserved",
                "d03_result_projection": "status, reported, length, knownness and known values",
                "kernel_runtime_tested": false, "production_qualified": false,
                "windows_ownership_tested": false, "f08_f09_qualified": false,
                "durability_tested": false, "performance_measured": false,
            },
        })
    );
}

fn counts(b: &Bridge, category: Category) -> (u64, u64) {
    let check = b.oracle.checks[category.index()];
    (check.passed, check.failed)
}

#[test]
fn normal_candidate() {
    use Child::*;
    let mut b = Bridge::new(Fault::None, true);
    let outcome = schedule(&mut b, Open::Hit(0, 2, 0));
    summarize(&b, &outcome);
    assert_eq!(outcome, Ok(()));
    assert!(path_matches(&b.calls, false));
    assert_eq!(b.guard_failures, 0);
    assert_eq!(
        b.bindings.keys().copied().collect::<Vec<_>>(),
        [F0, W, C0, R, F1, C1, H]
    );
    assert!(b.bindings.values().all(|binding| binding.completed));
    assert_eq!(b.committed.keys().copied().collect::<Vec<_>>(), [W, R, H]);
    assert!(agrees(&b.committed[&W], Status::IoError, 0, &[]));
    for reader in [R, H] {
        assert!(agrees(
            &b.committed[&reader],
            Status::Ok,
            2,
            &[Some(0x42), Some(0)]
        ));
    }
    assert_eq!(
        (
            b.origin_checks,
            b.projection_checks,
            b.guard_calls,
            b.guard_checks
        ),
        (3, 2, 32, 36)
    );
    assert_eq!(counts(&b, Category::Ownership), (8, 0));
    assert_eq!(counts(&b, Category::OriginResults), (5, 0));
    assert_eq!(counts(&b, Category::CacheLineage), (2, 0));
    assert_eq!(b.oracle.checks.iter().map(|c| c.failed).sum::<u64>(), 0);
}

#[test]
fn late_token_candidate() {
    use Child::*;
    let mut b = Bridge::new(Fault::LateToken, true);
    let outcome = schedule(&mut b, Open::Hit(0, 2, 0));
    summarize(&b, &outcome);
    assert!(
        expected_late_token(&b, &outcome),
        "{outcome:?}, retention failures: {}",
        b.guard_failures
    );
    assert_eq!(b.bindings.keys().copied().collect::<Vec<_>>(), [F0, W, C0]);
    assert!(b.bindings.values().all(|binding| binding.completed));
    assert_eq!(b.committed.keys().copied().collect::<Vec<_>>(), [W]);
    assert!(agrees(&b.committed[&W], Status::IoError, 0, &[]));
    assert_eq!(
        (
            b.origin_checks,
            b.projection_checks,
            b.guard_calls,
            b.guard_checks
        ),
        (3, 0, 16, 7)
    );
    assert_eq!(counts(&b, Category::Ownership), (4, 0));
    assert_eq!(counts(&b, Category::OriginResults), (3, 0));
    assert_eq!(counts(&b, Category::CacheLineage), (0, 1));
    assert_eq!(b.oracle.checks.iter().map(|c| c.failed).sum::<u64>(), 1);
}

#[test]
fn origin_read_with_identical_bytes_does_not_count_as_s9_hit() {
    let mut b = Bridge::new(Fault::None, false);
    assert_eq!(schedule(&mut b, Open::Read(0, 2)), Ok(()));
    assert!(agrees(
        &b.committed[&Child::H],
        Status::Ok,
        2,
        &[Some(0x42), Some(0)]
    ));
    assert!(!path_matches(&b.calls, false));
    assert!(b.calls.contains(&(9, "read")));
    assert_eq!(b.bindings[&Child::H].io.target, IoTarget::OriginRead);
    assert_eq!(counts(&b, Category::CacheLineage), (1, 0));
    println!(
        "ISSUE94_JSON {}",
        json!({
            "record": "control", "control": "s9_wrong_route_equal_bytes", "detected": true,
            "actual_api": "read", "actual_d07_target": "OriginRead",
            "expected_api": "hit", "claim": caller(&b.committed[&Child::H]),
        })
    );
}

#[test]
fn projected_claim_preserves_status_count_length_knownness_and_value() {
    let data = vec![Some(0x42), Some(0)];
    let claim = CallerResult {
        status: Status::Ok,
        reported: 2,
        data: data.clone(),
    };
    assert!(agrees(&claim, Status::Ok, 2, &data));
    for changed in [
        CallerResult {
            status: Status::IoError,
            ..claim.clone()
        },
        CallerResult {
            reported: 1,
            ..claim.clone()
        },
        CallerResult {
            data: vec![Some(0x42)],
            ..claim.clone()
        },
        CallerResult {
            data: vec![Some(0x42), None],
            ..claim.clone()
        },
        CallerResult {
            data: vec![Some(0x42), Some(0x43)],
            ..claim.clone()
        },
    ] {
        assert!(!agrees(&changed, Status::Ok, 2, &data));
    }
    let unknown = CallerResult {
        data: vec![Some(0x42), None],
        ..claim
    };
    assert_eq!(caller(&unknown)["values"], json!([0x42, null]));
    assert_eq!(caller(&unknown)["known"], json!([true, false]));
    println!(
        "ISSUE94_JSON {}",
        json!({
            "record": "control", "control": "projection_fields", "detected": true,
            "rejected_changes": ["status", "reported", "length", "knownness", "value"],
        })
    );
}

#[test]
fn missing_initial_oracle_bind_stops_before_stale_publication() {
    let mut b = Bridge::new(Fault::None, false);
    assert_eq!(b.candidate.bind(0, 0), Ok(()));
    b.open(Child::F0, Open::Fill(0), false).unwrap();
    b.transfer(Child::F0, 0, LINE).unwrap();
    b.complete(Child::F0, Status::Ok, LINE).unwrap();
    let result = b.open(Child::C0, Open::CacheWrite(Child::F0, 0), false);
    assert!(
        matches!(
            result,
            Err(Stop::Oracle {
                category: Category::Ownership,
                code: ViolationCode::InvalidOwnership,
                ..
            })
        ),
        "{result:?}"
    );
    assert_eq!(counts(&b, Category::CacheLineage), (0, 0));
    println!(
        "ISSUE94_JSON {}",
        json!({
            "record": "control", "control": "missing_initial_oracle_bind", "detected": true,
            "category": "ownership", "code": "INVALID_OWNERSHIP",
        })
    );
}

#[test]
fn late_token_violation_with_retention_fault_does_not_pass() {
    let mut b = Bridge::new(Fault::LateToken, false);
    prepare_stale_publication(&mut b).unwrap();
    assert_eq!(b.guard_failures, 0);

    // Fault in the bridge's test snapshot only. D03 still uses the existing LateToken fault.
    b.committed.get_mut(&Child::W).unwrap().reported = 1;
    let outcome = publish_old_fill(&mut b);
    assert!(is_stale_publication(&outcome), "{outcome:?}");
    assert!(path_matches(&b.calls, true));
    assert_eq!(b.guard_failures, 1);
    assert!(!expected_late_token(&b, &outcome));
    println!(
        "ISSUE94_JSON {}",
        json!({
            "record": "control", "control": "simultaneous_stale_publication_and_retention_fault",
            "detected": true, "first_violation": "STALE_PUBLICATION",
            "retained_guard_failures": b.guard_failures, "expected_late_token_detected": false,
        })
    );
}
