#[path = "replay_contract/d01_drain.rs"]
mod d01_drain;
#[path = "replay_contract/d01_position.rs"]
mod d01_position;
#[path = "replay_contract/d01_stop/mod.rs"]
mod d01_stop;

use cache_model::replay::{run_trace, run_trace_with_fault};
use cache_types::{
    evidence::{
        Category, Fault, Outcome, Terminal, ViolationCode, encode_evidence, parse_evidence,
    },
    trace::{Decision, parse_trace},
};

fn trace(initial: &str, events: &[String]) -> cache_types::trace::TraceV1 {
    trace_options(initial, events, u64::MAX, 4096)
}

fn trace_options(
    initial: &str,
    events: &[String],
    limit: u64,
    line_size: usize,
) -> cache_types::trace::TraceV1 {
    parse_trace(&format!(
        r#"{{"schema_version":1,"seed":"42","capacity":"{}","line_size":{line_size},"slot_count":1,"counter_limit":"{limit}","initial_hex":"{initial}","events":[{}]}}"#,
        initial.len() / 2, events.join(",")
    )).unwrap()
}

fn read(request: u64, offset: u64, length: u64) -> String {
    format!(
        r#"{{"event":"read_submit","request":"{request}","offset":"{offset}","length":"{length}"}}"#
    )
}
fn io(io: u64, request: u64, target: &str) -> String {
    format!(
        r#"{{"event":"io_submit","io":"{io}","request":"{request}","target":"{target}","slot":null,"source":null}}"#
    )
}
fn transfer(io: u64, offset: u64, length: u64) -> String {
    format!(r#"{{"event":"io_transfer","io":"{io}","offset":"{offset}","length":"{length}"}}"#)
}
fn complete(io: u64, status: &str, reported: u64) -> String {
    format!(r#"{{"event":"io_complete","io":"{io}","status":"{status}","reported":"{reported}"}}"#)
}
fn commit(request: u64, io: u64) -> String {
    format!(r#"{{"event":"read_commit","request":"{request}","io":"{io}"}}"#)
}
fn assert_read(request: u64, data: &str, known: &str) -> String {
    format!(r#"{{"event":"assert_read","request":"{request}","data":"{data}","known":"{known}"}}"#)
}
fn baseline() -> Vec<String> {
    vec![
        read(1, 0, 2),
        io(1, 1, "origin_read"),
        transfer(1, 0, 2),
        complete(1, "ok", 2),
        commit(1, 1),
        assert_read(1, "4141", "11"),
    ]
}

#[test]
fn literal_origin_read_has_independent_observations_and_reproducible_report() {
    let input = trace("4141", &baseline());
    let result = run_trace(&input);
    assert_eq!(result, run_trace(&input));
    let report = result.evidence();
    assert_eq!(report.outcome, Outcome::Passed);
    assert_eq!(report.terminal, Terminal::Drained);
    assert_eq!(report.events_executed, 6);
    assert_eq!(report.meaningful_observations(), 4);
    assert_eq!(report.assertions_checked(), 1);
    assert_eq!(report.checks[Category::OriginResults.index()].passed, 2);
    assert_eq!(report.checks[Category::Ownership.index()].passed, 2);
    assert_eq!(result.decision(4), Some(Decision::Accepted));
    assert_eq!(result.decision(5), None);
    assert_eq!(result.caller_result(1).unwrap().data(), vec![65, 65]);
    assert_eq!(
        parse_evidence(&encode_evidence(report).unwrap()).unwrap(),
        *report
    );
}

#[test]
fn empty_and_assert_only_are_inconclusive_not_zero_test_success() {
    for events in [
        vec![],
        vec![r#"{"event":"assert_origin","offset":"0","data":"4141","known":"11"}"#.to_owned()],
    ] {
        let result = run_trace(&trace("4141", &events));
        assert_eq!(result.evidence().outcome, Outcome::Inconclusive);
        assert_eq!(result.evidence().meaningful_observations(), 0);
        assert_eq!(result.evidence().terminal, Terminal::Drained);
    }
}

#[test]
fn actual_completion_and_parent_commit_have_separate_pending_counts() {
    let events = baseline();
    let before_complete = run_trace(&trace("4141", &events[..3]));
    assert_eq!(before_complete.evidence().pending_requests, 1);
    assert_eq!(before_complete.evidence().pending_ios, 1);
    let completed = run_trace(&trace("4141", &events[..4]));
    assert_eq!(completed.evidence().pending_requests, 1);
    assert_eq!(completed.evidence().pending_ios, 0);
    assert_eq!(completed.evidence().terminal, Terminal::Pending);
    assert_eq!(completed.evidence().outcome, Outcome::Inconclusive);
    let committed_not_retired = run_trace(&trace("4141", &events[..5]));
    assert_eq!(committed_not_retired.evidence().terminal, Terminal::Drained);
}

#[test]
fn first_semantic_failure_stops_before_trailing_assertions() {
    let mut events = baseline();
    events.insert(4, complete(1, "ok", 2));
    let result = run_trace(&trace("4141", &events));
    let report = result.evidence();
    assert_eq!(report.outcome, Outcome::Failed);
    assert_eq!(report.terminal, Terminal::Stopped);
    assert_eq!(report.events_executed, 5);
    assert_eq!(report.violation.as_ref().unwrap().event_index, 4);
    assert_eq!(
        report.violation.as_ref().unwrap().code,
        ViolationCode::DuplicateCompletion
    );
    assert_eq!(report.assertions_checked(), 0);
    assert_eq!(report.checks.iter().map(|c| c.failed).sum::<u64>(), 0);
    assert_eq!(result.decision(4), None);
}

#[test]
fn incomplete_commit_is_pending_and_origin_error_is_preserved() {
    let mut events = baseline();
    events.insert(3, commit(1, 1));
    events[4] = complete(1, "io_error", 1);
    events[6] = assert_read(1, "41", "1");
    let result = run_trace(&trace("4141", &events));
    assert_eq!(result.decision(3), Some(Decision::Pending));
    assert_eq!(result.caller_result(1).unwrap().reported(), 1);
    assert_eq!(
        result.caller_result(1).unwrap().status(),
        cache_types::trace::IoStatus::IoError
    );
    assert_eq!(result.evidence().outcome, Outcome::Passed);
}

#[test]
fn coverage_and_overlap_are_backend_and_semantic_failures_not_decisions() {
    let events = vec![
        read(1, 0, 2),
        io(1, 1, "origin_read"),
        transfer(1, 0, 1),
        complete(1, "ok", 2),
    ];
    let r = run_trace(&trace("4141", &events));
    assert_eq!(
        r.evidence().violation.as_ref().unwrap().code,
        ViolationCode::ReadReportedUnsampled
    );
    assert_eq!(
        r.evidence().checks[Category::OriginResults.index()].failed,
        1
    );
    let events = vec![
        read(1, 0, 2),
        io(1, 1, "origin_read"),
        transfer(1, 0, 1),
        transfer(1, 0, 1),
    ];
    let r = run_trace(&trace("4141", &events));
    assert_eq!(
        r.evidence().violation.as_ref().unwrap().code,
        ViolationCode::TransferOverlap
    );
}

fn write(request: u64, offset: u64, data: &str, fua: bool) -> String {
    format!(
        r#"{{"event":"write_submit","request":"{request}","offset":"{offset}","data":"{data}","fua":{fua}}}"#
    )
}
fn discard(request: u64, offset: u64, length: u64) -> String {
    format!(
        r#"{{"event":"discard_submit","request":"{request}","offset":"{offset}","length":"{length}"}}"#
    )
}
fn mutation_commit(request: u64, io: u64) -> String {
    format!(r#"{{"event":"mutation_commit","request":"{request}","io":"{io}"}}"#)
}
fn persist(io: u64, offset: u64, length: u64) -> String {
    format!(r#"{{"event":"origin_persist","io":"{io}","offset":"{offset}","length":"{length}"}}"#)
}
fn control(event: &str, request: u64) -> String {
    format!(r#"{{"event":"{event}","request":"{request}"}}"#)
}
fn origin(data: &str, known: &str) -> String {
    format!(r#"{{"event":"assert_origin","offset":"0","data":"{data}","known":"{known}"}}"#)
}
fn power_loss() -> String {
    r#"{"event":"power_loss"}"#.to_owned()
}

#[test]
fn ordinary_write_success_is_not_durable_and_failed_partial_effect_is_real() {
    let events = vec![
        write(1, 0, "4242", false),
        io(1, 1, "origin_write"),
        transfer(1, 0, 2),
        complete(1, "ok", 2),
        mutation_commit(1, 1),
        origin("4242", "11"),
        power_loss(),
        origin("4141", "11"),
    ];
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(r.evidence().terminal, Terminal::PowerLoss);
    assert_eq!(r.evidence().abandoned_requests, 0);
    let events = vec![
        write(1, 0, "4242", false),
        io(1, 1, "origin_write"),
        transfer(1, 0, 1),
        complete(1, "io_error", 0),
        mutation_commit(1, 1),
        origin("4241", "11"),
        control("retire_request", 1),
        persist(1, 0, 1),
        power_loss(),
        origin("4241", "11"),
    ];
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(
        r.caller_result(1).unwrap().status(),
        cache_types::trace::IoStatus::IoError
    );
    assert_eq!(r.caller_result(1).unwrap().reported(), 0);
}

#[test]
fn old_persist_cannot_regress_newer_durable_version() {
    let events = vec![
        write(1, 0, "42", false),
        io(1, 1, "origin_write"),
        transfer(1, 0, 1),
        write(2, 0, "43", false),
        io(2, 2, "origin_write"),
        transfer(2, 0, 1),
        persist(2, 0, 1),
        persist(1, 0, 1),
        power_loss(),
        origin("43", "1"),
    ];
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(r.evidence().abandoned_requests, 2);
    assert_eq!(r.evidence().abandoned_ios, 2);
}

#[test]
fn discard_unknownness_and_fragmented_origin_read_are_not_latest_snapshot_comparison() {
    let events = vec![
        discard(1, 0, 2),
        io(1, 1, "origin_discard"),
        transfer(1, 0, 2),
        complete(1, "ok", 2),
        write(2, 0, "42", false),
        io(2, 2, "origin_write"),
        transfer(2, 0, 1),
        origin("4200", "10"),
        read(3, 0, 2),
        io(3, 3, "origin_read"),
        transfer(3, 0, 2),
        complete(3, "ok", 2),
        commit(3, 3),
        assert_read(3, "4200", "10"),
    ];
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().violation, None);
    let events = vec![
        read(1, 0, 2),
        io(1, 1, "origin_read"),
        transfer(1, 0, 1),
        write(2, 0, "4242", false),
        io(2, 2, "origin_write"),
        transfer(2, 0, 2),
        complete(2, "ok", 2),
        transfer(1, 1, 1),
        complete(1, "ok", 2),
        commit(1, 1),
        assert_read(1, "4142", "11"),
    ];
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().violation, None);
}

#[test]
fn fua_and_flush_backend_promises_are_separate_from_candidate_safety() {
    let events = vec![
        write(1, 0, "42", true),
        io(1, 1, "origin_write"),
        transfer(1, 0, 1),
        complete(1, "ok", 1),
    ];
    let r = run_trace(&trace("41", &events));
    assert_eq!(
        r.evidence().violation.as_ref().unwrap().code,
        ViolationCode::FuaNotDurable
    );
    assert_eq!(
        r.evidence().checks[Category::OriginResults.index()].passed,
        1
    );
    assert_eq!(r.evidence().checks[Category::Durability.index()].failed, 1);
    let mut durable = events.clone();
    durable.insert(3, persist(1, 0, 1));
    assert_eq!(run_trace(&trace("41", &durable)).evidence().violation, None);
    let events = vec![
        write(1, 0, "42", false),
        control("flush_submit", 2),
        io(2, 2, "origin_flush"),
        io(1, 1, "origin_write"),
        transfer(1, 0, 1),
        complete(1, "io_error", 0),
        io(3, 2, "origin_flush"),
        complete(3, "ok", 0),
    ];
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.decision(2), Some(Decision::Pending));
    assert_eq!(r.decision(6), Some(Decision::Accepted));
    assert_eq!(
        r.evidence().violation.as_ref().unwrap().code,
        ViolationCode::FlushNotDurable
    );
}

#[test]
fn newer_durable_write_covers_flush_frontier_but_later_incomplete_write_is_not_in_frontier() {
    let events = vec![
        write(1, 0, "42", false),
        io(1, 1, "origin_write"),
        transfer(1, 0, 1),
        complete(1, "ok", 1),
        control("flush_submit", 2),
        write(3, 0, "43", false),
        io(3, 3, "origin_write"),
        transfer(3, 0, 1),
        persist(3, 0, 1),
        io(2, 2, "origin_flush"),
        complete(2, "ok", 0),
        power_loss(),
        origin("43", "1"),
    ];
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.decision(9), Some(Decision::Accepted));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
}

#[test]
fn power_loss_is_terminal_and_reports_abandoned_not_fabricated_completion() {
    let events = vec![
        read(1, 0, 1),
        io(1, 1, "origin_read"),
        power_loss(),
        origin("41", "1"),
    ];
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().terminal, Terminal::PowerLoss);
    assert_eq!(r.evidence().pending_requests, 0);
    assert_eq!(r.evidence().pending_ios, 0);
    assert_eq!(r.evidence().abandoned_requests, 1);
    assert_eq!(r.evidence().abandoned_ios, 1);
    assert!(r.caller_result(1).is_none());
    let mut events = events;
    events.push(complete(1, "ok", 0));
    let r = run_trace(&trace("41", &events));
    assert_eq!(
        r.evidence().violation.as_ref().unwrap().code,
        ViolationCode::PostPowerLoss
    );
    assert_eq!(r.evidence().abandoned_ios, 1);
    assert!(encode_evidence(r.evidence()).is_ok());
}

#[test]
fn cancel_flags_do_not_complete_or_release_and_retirement_preserves_results() {
    let mut events = baseline();
    events.insert(3, control("cancel_request", 1));
    events.insert(4, control("retire_request", 1));
    events.push(control("cancel_request", 1));
    events.push(control("retire_request", 1));
    events.push(assert_read(1, "4141", "11"));
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.decision(4), Some(Decision::Pending));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    events.push(control("cancel_request", 1));
    let r = run_trace(&trace("4141", &events));
    assert_eq!(
        r.evidence().violation.as_ref().unwrap().code,
        ViolationCode::InvalidPhase
    );
}

#[test]
fn zero_length_transfers_are_noops_and_unapplied_persist_is_semantic_error() {
    let events = vec![
        write(1, 1, "", true),
        io(1, 1, "origin_write"),
        transfer(1, 0, 0),
        transfer(1, 0, 0),
        persist(1, 0, 0),
        complete(1, "ok", 0),
        mutation_commit(1, 1),
        power_loss(),
        origin("41", "1"),
    ];
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    let events = vec![
        write(1, 0, "42", false),
        io(1, 1, "origin_write"),
        persist(1, 0, 1),
    ];
    assert_eq!(
        run_trace(&trace("41", &events))
            .evidence()
            .violation
            .as_ref()
            .unwrap()
            .code,
        ViolationCode::InvalidPhase
    );
}

#[test]
fn live_parent_limit_is_exact_and_rejected_parent_can_retire_without_commit() {
    let mut events: Vec<_> = (1..=1025).map(|r| read(r, 0, 0)).collect();
    events.push(control("retire_request", 1025));
    events.push(io(1, 1, "origin_read"));
    events.push(complete(1, "ok", 0));
    events.push(commit(1, 1));
    events.push(control("retire_request", 1));
    events.push(read(1026, 0, 0));
    let r = run_trace(&trace("", &events));
    assert_eq!(r.decision(1023), Some(Decision::Accepted));
    assert_eq!(r.decision(1024), Some(Decision::Rejected));
    assert_eq!(r.decision(1025), Some(Decision::Accepted));
    assert_eq!(r.decision(1030), Some(Decision::Accepted));
    assert_eq!(r.evidence().violation, None);
}

#[test]
fn result_assertion_requires_committed_parent_as_a_lifecycle_precondition() {
    let r = run_trace(&trace("41", &[read(1, 0, 1), assert_read(1, "41", "1")]));
    assert_eq!(
        r.evidence().violation.as_ref().unwrap().code,
        ViolationCode::InvalidPhase
    );
    assert_eq!(r.evidence().assertions_checked(), 0);
}

#[test]
fn retained_results_and_future_result_reservations_enforce_exact_cell_budget() {
    const MIB: u64 = 1_048_576;
    let initial = "41".repeat(MIB as usize);
    let mut events = Vec::new();
    for id in 1..=15 {
        events.extend([
            read(id, 0, MIB),
            io(id, id, "origin_read"),
            transfer(id, 0, MIB),
            complete(id, "ok", MIB),
            commit(id, id),
            control("retire_request", id),
        ]);
    }
    let at = events.len();
    events.extend([read(16, 0, MIB), io(16, 16, "origin_read"), read(17, 0, 1)]);
    let r = run_trace(&trace(&initial, &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(at), Some(Decision::Accepted));
    assert_eq!(r.decision(at + 1), Some(Decision::Pending));
    assert_eq!(r.decision(at + 2), Some(Decision::Rejected));
    assert_eq!(r.caller_result(1).unwrap().reported(), MIB);
    let usage = r.resource_usage();
    assert_eq!(usage.owned_cells, 16 * MIB as usize);
    assert_eq!(usage.peak_owned_cells, 16 * MIB as usize);
    assert_eq!(usage.oracle_owned_cells, usage.owned_cells);
    assert_eq!(usage.peak_oracle_owned_cells, usage.peak_owned_cells);
}

#[test]
fn retired_mutation_history_retains_owned_budget_and_persistability() {
    const MIB: u64 = 1_048_576;
    let initial = "41".repeat(MIB as usize);
    let mut events = Vec::new();
    for id in 1..=16 {
        events.extend([
            discard(id, 0, MIB),
            io(id, id, "origin_discard"),
            transfer(id, 0, MIB),
            complete(id, "io_error", 0),
            mutation_commit(id, id),
            control("retire_request", id),
        ]);
    }
    let at = events.len();
    events.extend([discard(17, 0, 1), persist(1, 0, 1), power_loss()]);
    let r = run_trace(&trace(&initial, &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(at), Some(Decision::Rejected));
    assert!(!r.origin()[0].known());
    assert!(r.origin()[1].known());
    let usage = r.resource_usage();
    assert_eq!(usage.owned_cells, 16 * MIB as usize);
    assert_eq!(usage.oracle_owned_cells, usage.owned_cells);
}

fn bind(line: u64) -> String {
    format!(r#"{{"event":"slot_bind","slot":"0","line":"{line}"}}"#)
}
fn fill(request: u64, line: u64) -> String {
    format!(r#"{{"event":"fill_begin","request":"{request}","line":"{line}"}}"#)
}
fn cache_io(io: u64, request: u64, source: Option<u64>) -> String {
    let (target, source) = source.map_or(("cache_read", "null".to_owned()), |id| {
        ("cache_write", format!("\"{id}\""))
    });
    format!(
        r#"{{"event":"io_submit","io":"{io}","request":"{request}","target":"{target}","slot":"0","source":{source}}}"#
    )
}
fn publish(io: u64) -> String {
    format!(r#"{{"event":"cache_publish","io":"{io}"}}"#)
}
fn cache_visible(valid: bool) -> String {
    format!(r#"{{"event":"assert_cache","slot":"0","valid":{valid}}}"#)
}
fn invalidate() -> String {
    r#"{"event":"epoch_invalidate","reason":"disable"}"#.to_owned()
}
fn resume() -> String {
    r#"{"event":"resume_cache"}"#.to_owned()
}
fn warm(line: u64, len: u64) -> Vec<String> {
    vec![
        bind(line),
        fill(1, line),
        io(1, 1, "origin_read"),
        transfer(1, 0, len),
        complete(1, "ok", len),
        cache_io(2, 1, Some(1)),
        transfer(2, 0, len),
        complete(2, "ok", len),
        publish(2),
    ]
}

#[test]
fn cold_fill_and_cached_read_survive_source_retirement() {
    let mut events = warm(0, 2);
    events.extend([
        control("retire_request", 1),
        cache_visible(true),
        read(2, 0, 2),
        cache_io(3, 2, None),
        transfer(3, 0, 2),
        complete(3, "ok", 2),
        commit(2, 3),
        assert_read(2, "4141", "11"),
    ]);
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(
        r.evidence().checks[Category::CacheLineage.index()].passed,
        3
    );
    assert_eq!(r.resource_usage().owned_cells, 4); // read result + child; slot is fixed media.
}

#[test]
fn stale_fill_is_rejected_but_faulty_candidate_fails_independent_lineage_check() {
    for final_value in ["42", "41"] {
        // Includes byte-equal ABA; lineage must still be stale.
        let mut events = warm(0, 1)[..5].to_vec();
        events.extend([
            write(2, 0, "42", false),
            io(3, 2, "origin_write"),
            transfer(3, 0, 1),
            complete(3, "ok", 1),
            mutation_commit(2, 3),
        ]);
        if final_value == "41" {
            events.extend([
                write(3, 0, "41", false),
                io(4, 3, "origin_write"),
                transfer(4, 0, 1),
                complete(4, "ok", 1),
                mutation_commit(3, 4),
            ]);
        }
        events.extend([
            cache_io(2, 1, Some(1)),
            transfer(2, 0, 1),
            complete(2, "ok", 1),
            publish(2),
        ]);
        let input = trace("41", &events);
        let good = run_trace(&input);
        assert_eq!(good.decision(events.len() - 1), Some(Decision::Rejected));
        assert_eq!(
            good.evidence().outcome,
            Outcome::Passed,
            "{:?}",
            good.evidence()
        );
        let bad = run_trace_with_fault(&input, Fault::StaleFill);
        assert_eq!(
            bad.evidence().violation.as_ref().unwrap().code,
            ViolationCode::StalePublication
        );
        assert_eq!(
            bad.evidence().checks[Category::CacheLineage.index()].failed,
            1
        );
        assert_eq!(bad.evidence().outcome, Outcome::Failed);
    }
}

#[test]
fn early_ack_mutant_is_caught_before_any_actual_completion() {
    let events = vec![
        write(1, 0, "42", false),
        io(1, 1, "origin_write"),
        mutation_commit(1, 1),
        transfer(1, 0, 1),
        complete(1, "ok", 1),
        mutation_commit(1, 1),
    ];
    let input = trace("41", &events);
    let good = run_trace(&input);
    assert_eq!(good.decision(2), Some(Decision::Pending));
    assert_eq!(good.evidence().outcome, Outcome::Passed);
    let bad = run_trace_with_fault(&input, Fault::EarlyAck);
    assert_eq!(
        bad.evidence().violation.as_ref().unwrap().code,
        ViolationCode::EarlyAck
    );
    assert_eq!(bad.evidence().events_executed, 3);
    assert_eq!(
        bad.evidence().checks[Category::OriginResults.index()].failed,
        1
    );
}

#[test]
fn cancelled_or_disabled_cache_writer_keeps_physical_lease_until_actual_completion() {
    for stop in [r#"{"event":"cancel_io","io":"2"}"#.to_owned(), invalidate()] {
        let mut events = warm(0, 1)[..6].to_vec();
        events.extend([
            stop,
            bind(0),
            transfer(2, 0, 1),
            complete(2, "ok", 1),
            bind(0),
        ]);
        let input = trace("41", &events);
        let good = run_trace(&input);
        assert_eq!(good.decision(7), Some(Decision::Pending));
        assert_eq!(good.decision(10), Some(Decision::Accepted));
        assert_eq!(
            good.evidence().outcome,
            Outcome::Passed,
            "{:?}",
            good.evidence()
        );
        let bad = run_trace_with_fault(&input, Fault::LateSlotReuse);
        assert_eq!(
            bad.evidence().violation.as_ref().unwrap().code,
            ViolationCode::LiveLeaseReused
        );
        assert_eq!(bad.evidence().checks[Category::Ownership.index()].failed, 1);
    }
}

#[test]
fn physical_overwrite_invalidates_old_visibility_even_if_new_writer_fails() {
    let mut events = warm(0, 1);
    events.extend([
        fill(2, 0),
        io(3, 2, "origin_read"),
        transfer(3, 0, 1),
        complete(3, "ok", 1),
        cache_io(4, 2, Some(3)),
        cache_visible(false),
        complete(4, "io_error", 0),
        cache_visible(false),
        publish(4),
        read(3, 0, 1),
        cache_io(5, 3, None),
    ]);
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(17), Some(Decision::Rejected));
    assert_eq!(r.decision(19), Some(Decision::Rejected));
}

#[test]
fn old_completed_write_cannot_publish_over_new_content_owner() {
    let mut events = warm(0, 1)[..8].to_vec();
    events.extend([
        fill(2, 0),
        io(3, 2, "origin_read"),
        transfer(3, 0, 1),
        complete(3, "ok", 1),
        cache_io(4, 2, Some(3)),
        transfer(4, 0, 1),
        complete(4, "ok", 1),
        publish(2),
        cache_visible(false),
        publish(4),
        cache_visible(true),
    ]);
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(15), Some(Decision::Rejected));
    assert_eq!(r.decision(17), Some(Decision::Accepted));
}

// Synthetic trace-v1 projection of the first 512 bytes of D01 GROW.
// The changed CHS bytes and sector counts come from the paired reads.
// Other bytes are synthetic. Line 1 represents a disjoint data line, not
// a real partition start. This model does not interpret partition tables.
#[test]
fn d01_mbr_invalidation_does_not_close_a_disjoint_cache_line() {
    let sector = |chs: &str, count: &str| {
        let mut bytes = "00".repeat(512);
        bytes.replace_range(451 * 2..453 * 2, chs);
        bytes.replace_range(458 * 2..462 * 2, count);
        bytes
    };
    let before = sector("3430", "00000100");
    let after = sector("5511", "00080100");
    let initial = before + &"00".repeat(4096 - 512) + &"41".repeat(4096);
    for line in [0, 1] {
        let at = line * 4096;
        let data = if line == 0 { "00080100" } else { "41414141" };
        for hit in [false, true] {
            for (stop_first, hold) in [(false, false), (true, false), (true, true)] {
                let mut events = warm(line, 4096);
                if hit {
                    events.extend([
                        read(2, at + 458, 4),
                        cache_io(3, 2, None),
                        transfer(3, 0, 4),
                    ]);
                } else {
                    events.truncate(7); // cache write in flight, not published
                }
                let mutation = [
                    write(8, 0, &after, false),
                    io(8, 8, "origin_write"),
                    transfer(8, 0, 512),
                    complete(8, "ok", 512),
                    mutation_commit(8, 8),
                ];
                if stop_first {
                    events.push(invalidate());
                }
                if !hold {
                    // Even a disabled cache still admits ordinary origin writes.
                    let start = events.len();
                    events.extend_from_slice(&mutation);
                    let overlap = run_trace(&trace(&initial, &events[..start + 2]));
                    assert_eq!(overlap.decision(start + 1), Some(Decision::Accepted));
                    assert_eq!(overlap.evidence().pending_ios, 2);
                }
                if hit {
                    events.extend([complete(3, "ok", 4), commit(2, 3)]);
                } else {
                    events.extend([complete(2, "ok", 4096), publish(2)]);
                }
                let old = events.len() - 1;
                let accepted = line != 0 && !stop_first;
                events.push(cache_visible(accepted));
                if hold {
                    // Only the external caller has withheld the mutation.
                    events.push(control("retire_request", 1));
                    let retired_fill = events.len() - 1;
                    if hit {
                        let prior = if line == 0 { "00000100" } else { data };
                        events.extend([
                            control("retire_request", 2),
                            io(4, 2, "origin_read"),
                            transfer(4, 0, 4),
                            complete(4, "ok", 4),
                            commit(2, 4),
                            assert_read(2, prior, "1111"),
                            control("retire_request", 2),
                        ]);
                    }
                    let cut = run_trace(&trace(&initial, &events));
                    assert_eq!(cut.evidence().pending_ios, 0);
                    assert_eq!(cut.decision(old), Some(Decision::Rejected));
                    assert_eq!(cut.decision(retired_fill), Some(Decision::Accepted));
                    if hit {
                        assert_eq!(cut.decision(retired_fill + 1), Some(Decision::Pending));
                        assert_eq!(cut.decision(events.len() - 1), Some(Decision::Accepted));
                    }
                    events.extend_from_slice(&mutation);
                }
                if !stop_first {
                    events.push(invalidate());
                }
                let restart = events.len();
                events.extend([resume(), cache_visible(false)]);
                if hit && !hold && !accepted {
                    events.extend([
                        io(4, 2, "origin_read"),
                        transfer(4, 0, 4),
                        complete(4, "ok", 4),
                        commit(2, 4),
                    ]);
                }
                if hit && !hold {
                    events.push(assert_read(2, data, "1111"));
                }
                events.extend([
                    read(9, at + 458, 4),
                    io(9, 9, "origin_read"),
                    transfer(9, 0, 4),
                    complete(9, "ok", 4),
                    commit(9, 9),
                    assert_read(9, data, "1111"),
                ]);
                let result = run_trace(&trace(&initial, &events));
                let evidence = result.evidence();
                assert_eq!(
                    evidence.outcome,
                    Outcome::Passed,
                    "{line} {hit} {stop_first} {hold}: {evidence:?}"
                );
                assert_eq!(evidence.terminal, Terminal::Drained);
                let expected = if accepted {
                    Decision::Accepted
                } else {
                    Decision::Rejected
                };
                assert_eq!(result.decision(old), Some(expected));
                assert_eq!(result.decision(restart), Some(Decision::Accepted));
                assert_eq!(result.caller_result(8).unwrap().reported(), 512);
            }
        }
    }
}

#[test]
fn d01_paging_write_rejects_a_delayed_fill_of_either_shared_guard_line() {
    // D01 paging-tail1, requests 6..9. Only ranges, transfer sizes, order and
    // successful completions are from the guest. Rebase on a partition-relative
    // 64 KiB boundary so every supported line keeps its original alignment.
    // The payloads, fill, delayed SSD completion and hit attempt are synthetic.
    const BLOCK: u64 = 4096;
    const WINDOW: usize = 65536;
    const DATA: u64 = (6_914_048 - 1_048_576) % WINDOW as u64;
    let left = "4c".repeat(BLOCK as usize);
    let right = "52".repeat(BLOCK as usize);
    let changed = "42".repeat(BLOCK as usize);
    let known = "1".repeat(BLOCK as usize);
    let mut initial = "41".repeat(WINDOW);
    let hex = |offset: u64| 2 * offset as usize;
    initial.replace_range(hex(DATA - BLOCK)..hex(DATA), &left);
    initial.replace_range(hex(DATA + BLOCK)..hex(DATA + 2 * BLOCK), &right);

    for size in [4096, 8192, 16384, 32768, 65536] {
        // The left guard ends at a 32 KiB boundary. The right guard starts
        // one page into that region. Check both disjoint and shared lines.
        for (seed, shared) in [
            (DATA - BLOCK, size == 65536),
            (DATA, true),
            (DATA + BLOCK, size >= 8192),
        ] {
            let mut events = vec![
                read(6, DATA - BLOCK, BLOCK),
                io(6, 6, "origin_read"),
                transfer(6, 0, BLOCK),
                complete(6, "ok", BLOCK),
                commit(6, 6),
                assert_read(6, &left, &known),
            ];
            let fill = warm(seed / size, size);
            events.extend_from_slice(&fill[..7]); // transferred, not yet complete
            events.extend([
                write(7, DATA, &changed, false),
                io(7, 7, "origin_write"),
                transfer(7, 0, BLOCK),
                complete(7, "ok", BLOCK),
                mutation_commit(7, 7),
            ]);
            events.extend_from_slice(&fill[7..]);
            let publication = events.len() - 1;
            events.extend([cache_visible(!shared), read(8, DATA, BLOCK)]);
            let hit = events.len();
            events.extend([
                cache_io(18, 8, None),
                io(8, 8, "origin_read"),
                transfer(8, 0, BLOCK),
                complete(8, "ok", BLOCK),
                commit(8, 8),
                assert_read(8, &changed, &known),
                read(9, DATA + BLOCK, BLOCK),
                io(9, 9, "origin_read"),
                transfer(9, 0, BLOCK),
                complete(9, "ok", BLOCK),
                commit(9, 9),
                assert_read(9, &right, &known),
            ]);

            let input = trace_options(&initial, &events, u64::MAX, size as usize);
            let result = run_trace(&input);
            let report = result.evidence();
            assert_eq!(report.outcome, Outcome::Passed, "{size} {seed}: {report:?}");
            assert_eq!(report.terminal, Terminal::Drained);
            let expected = if shared {
                Decision::Rejected
            } else {
                Decision::Accepted
            };
            assert_eq!(result.decision(publication), Some(expected));
            assert_eq!(result.decision(hit), Some(Decision::Rejected));

            let faulty = run_trace_with_fault(&input, Fault::StaleFill);
            if shared {
                let failure = faulty.evidence().violation.as_ref().unwrap();
                assert_eq!(failure.code, ViolationCode::StalePublication);
                assert_eq!(failure.event_index, publication as u64);
            } else {
                assert_eq!(faulty.evidence().outcome, Outcome::Passed);
                assert_eq!(faulty.decision(publication), Some(Decision::Accepted));
            }
        }
    }
}

#[test]
fn reformat_write_invalidates_the_ninth_line_before_forwarding() {
    // D01 request 217. Rebase partition line 375 to zero. Only the offset
    // within the line and the length come from the trace. Data and the
    // short error ending at the last line boundary are synthetic.
    use cache_types::trace::IoStatus;
    let initial = "41".repeat(9 * 4096);
    let payload = "42".repeat(31_232);
    for (transferred, status, reported, expected, tail) in [
        (31_232, "ok", 31_232, IoStatus::Ok, "42"),
        (30_720, "io_error", 0, IoStatus::IoError, "41"),
    ] {
        let mut events = warm(8, 4096);
        events.extend([
            cache_visible(true),
            write(2, 2048, &payload, false),
            cache_visible(false),
            io(3, 2, "origin_write"),
            transfer(3, 0, transferred),
            complete(3, status, reported),
            mutation_commit(2, 3),
            cache_visible(false),
            read(3, 8 * 4096, 1024),
        ]);
        let hit = events.len();
        events.extend([
            cache_io(4, 3, None),
            io(5, 3, "origin_read"),
            transfer(5, 0, 1024),
            complete(5, "ok", 1024),
            commit(3, 5),
            assert_read(
                3,
                &(tail.repeat(512) + &"41".repeat(512)),
                &"1".repeat(1024),
            ),
        ]);
        let result = run_trace(&trace(&initial, &events));
        let report = result.evidence();
        assert_eq!(report.outcome, Outcome::Passed, "{status}: {report:?}");
        assert_eq!(report.terminal, Terminal::Drained);
        assert_eq!(result.decision(hit), Some(Decision::Rejected));
        let write_result = result.caller_result(2).unwrap();
        assert_eq!(write_result.reported(), reported);
        assert_eq!(write_result.status(), expected);
    }
}

#[test]
fn d01_late_write_after_flush_invalidates_a_new_hit_or_fill() {
    // E88AFEA82B: after the end marker, WRITEs 7 and 9 hit disjoint ranges of
    // partition line 1194 (16 KiB) on either side of FLUSH 8. Rebase that line
    // to zero. Only the ranges, order and successful WRITEs come from P04.
    // The payloads, persistence step and intervening cache work are synthetic.
    const BLOCK: u64 = 4096;
    const LINE: usize = 16384;
    let initial = "41".repeat(LINE);
    let first = "42".repeat(BLOCK as usize);
    let last = "43".repeat(BLOCK as usize);
    let expected = format!("{last}{}{first}", "41".repeat(BLOCK as usize));

    for hit in [true, false] {
        let mut events = vec![
            write(7, 2 * BLOCK, &first, false),
            io(7, 7, "origin_write"),
            transfer(7, 0, BLOCK),
            complete(7, "ok", BLOCK),
            mutation_commit(7, 7),
            control("flush_submit", 8),
            io(8, 8, "origin_flush"),
            persist(7, 0, BLOCK),
            complete(8, "ok", 0),
            mutation_commit(8, 8),
        ];
        let warmup = warm(0, LINE as u64);
        // Start from the post-flush snapshot. In the fill case leave the
        // completed origin read available for a delayed physical cache write.
        events.extend_from_slice(&warmup[..5]);
        if hit {
            events.extend_from_slice(&warmup[5..]);
            events.extend([
                cache_visible(true),
                read(2, 0, 3 * BLOCK),
                cache_io(3, 2, None),
                transfer(3, 0, 3 * BLOCK),
            ]);
        }
        events.extend([
            write(9, 0, &last, false),
            cache_visible(false),
            io(9, 9, "origin_write"),
            transfer(9, 0, BLOCK),
            complete(9, "ok", BLOCK),
            mutation_commit(9, 9),
        ]);
        if hit {
            events.extend([complete(3, "ok", 3 * BLOCK), commit(2, 3)]);
        } else {
            events.extend_from_slice(&warmup[5..]);
        }
        let stale = events.len() - 1;
        events.push(cache_visible(false));
        if !hit {
            events.push(read(2, 0, 3 * BLOCK));
        }
        events.extend([
            io(4, 2, "origin_read"),
            transfer(4, 0, 3 * BLOCK),
            complete(4, "ok", 3 * BLOCK),
            commit(2, 4),
            assert_read(2, &expected, &"1".repeat(3 * BLOCK as usize)),
        ]);
        let input = trace_options(&initial, &events, u64::MAX, LINE);
        let result = run_trace(&input);
        assert_eq!(
            result.evidence().outcome,
            Outcome::Passed,
            "hit={hit}: {:?}",
            result.evidence()
        );
        assert_eq!(result.evidence().terminal, Terminal::Drained);
        assert_eq!(result.decision(stale), Some(Decision::Rejected));
        if !hit {
            let bad = run_trace_with_fault(&input, Fault::StaleFill);
            let failure = bad.evidence().violation.as_ref().unwrap();
            assert_eq!(failure.code, ViolationCode::StalePublication);
            assert_eq!(failure.event_index, stale as u64);
        }
    }
}

#[test]
fn writer_count_not_boolean_and_failed_partial_write_does_not_restore_visibility() {
    let mut events = warm(0, 2);
    events.extend([
        write(2, 0, "42", false),
        write(3, 1, "43", false),
        io(3, 2, "origin_write"),
        complete(3, "io_error", 0),
        fill(4, 0),
        read(5, 0, 1),
        cache_io(4, 5, None),
        io(5, 3, "origin_write"),
        transfer(5, 0, 1),
        complete(5, "io_error", 0),
        cache_visible(false),
        fill(6, 0),
    ]);
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(13), Some(Decision::Rejected));
    assert_eq!(r.decision(15), Some(Decision::Rejected));
    assert_eq!(r.decision(20), Some(Decision::Accepted));
}

#[test]
fn cache_short_error_or_missing_coverage_cannot_become_hit_and_fallback_preserves_origin_error() {
    let mut events = warm(0, 2);
    events.extend([
        read(2, 0, 2),
        cache_io(3, 2, None),
        transfer(3, 0, 1),
        complete(3, "ok", 2),
        commit(2, 3),
        io(4, 2, "origin_read"),
        transfer(4, 0, 1),
        complete(4, "io_error", 1),
        commit(2, 4),
        assert_read(2, "41", "1"),
    ]);
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.decision(13), Some(Decision::Rejected));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(
        r.caller_result(2).unwrap().status(),
        cache_types::trace::IoStatus::IoError
    );
}

#[test]
fn caller_commit_does_not_release_late_cache_child_or_mutate_immutable_result() {
    let mut events = warm(0, 1);
    events.extend([
        read(2, 0, 1),
        cache_io(3, 2, None),
        io(4, 2, "origin_read"),
        transfer(4, 0, 1),
        complete(4, "ok", 1),
        commit(2, 4),
        bind(0),
        control("retire_request", 2),
        transfer(3, 0, 1),
        complete(3, "ok", 1),
        assert_read(2, "41", "1"),
        control("retire_request", 2),
        bind(0),
    ]);
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(r.decision(15), Some(Decision::Pending));
    assert_eq!(r.decision(16), Some(Decision::Pending));
    assert_eq!(r.decision(21), Some(Decision::Accepted));
}

#[test]
fn zero_length_cache_reads_use_containing_half_open_line_not_previous_line() {
    let r = run_trace(&trace("", &[read(1, 0, 0), cache_io(1, 1, None)]));
    assert_eq!(r.decision(1), Some(Decision::Rejected));
    let mut events = warm(0, 2);
    events.extend([
        read(2, 1, 0),
        cache_io(3, 2, None),
        complete(3, "ok", 0),
        commit(2, 3),
        assert_read(2, "", ""),
        read(3, 2, 0),
        cache_io(4, 3, None),
    ]);
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(10), Some(Decision::Accepted));
    assert_eq!(r.decision(15), Some(Decision::Rejected));
    let mut events = warm(1, 1);
    events.extend([
        read(2, 4096, 0),
        cache_io(3, 2, None),
        complete(3, "ok", 0),
        commit(2, 3),
        read(3, 4095, 0),
        cache_io(4, 3, None),
    ]);
    let r = run_trace(&trace(&"41".repeat(4097), &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(10), Some(Decision::Accepted));
    assert_eq!(r.decision(14), Some(Decision::Rejected));
}

#[test]
fn counter_exhaustion_never_wraps_and_origin_passthrough_stays_available() {
    let mut events = warm(0, 1)[..6].to_vec();
    events.extend([
        cache_visible(false),
        bind(0),
        write(2, 0, "42", false),
        io(3, 2, "origin_write"),
        transfer(3, 0, 1),
        complete(3, "ok", 1),
        mutation_commit(2, 3),
        fill(3, 0),
        invalidate(),
        resume(),
        origin("42", "1"),
    ]);
    let r = run_trace(&trace_options("41", &events, 1, 4096));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(5), Some(Decision::Rejected));
    assert_eq!(r.decision(7), Some(Decision::Rejected));
    assert_eq!(r.decision(13), Some(Decision::Rejected));
    assert_eq!(r.decision(15), Some(Decision::Rejected));
}

#[test]
fn disabled_resume_waits_for_old_children_and_unforwarded_writers() {
    let mut events = warm(0, 1)[..6].to_vec();
    events.extend([
        invalidate(),
        resume(),
        transfer(2, 0, 1),
        complete(2, "ok", 1),
        resume(),
        cache_visible(false),
        write(2, 0, "42", false),
        invalidate(),
        resume(),
        io(3, 2, "origin_write"),
        complete(3, "io_error", 0),
        resume(),
    ]);
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(7), Some(Decision::Pending));
    assert_eq!(r.decision(10), Some(Decision::Accepted));
    assert_eq!(r.decision(14), Some(Decision::Pending));
    assert_eq!(r.decision(17), Some(Decision::Accepted));
}

#[test]
fn d01_epoch_stop_does_not_hold_an_origin_control_for_a_live_cache_lease() {
    // Counterexample to treating epoch_invalidate as a maintenance interlock.
    // Normal origin passthrough is intentional in trace v1.
    let mut events = warm(0, 1)[..6].to_vec();
    events.extend([
        invalidate(),
        r#"{"event":"cancel_io","io":"2"}"#.to_owned(),
        bind(0),
        discard(2, 0, 1),
        io(3, 2, "origin_discard"),
    ]);
    let prefix = run_trace(&trace("41", &events));
    assert_eq!(prefix.decision(8), Some(Decision::Pending));
    assert_eq!(prefix.decision(10), Some(Decision::Accepted));
    assert_eq!(prefix.evidence().pending_ios, 2);

    events.extend([
        complete(3, "io_error", 0),
        mutation_commit(2, 3),
        resume(),
        transfer(2, 0, 1),
        complete(2, "ok", 1),
        publish(2),
        resume(),
        cache_visible(false),
    ]);
    let result = run_trace(&trace("41", &events));
    assert_eq!(result.decision(13), Some(Decision::Pending));
    assert_eq!(result.decision(16), Some(Decision::Rejected));
    assert_eq!(result.decision(17), Some(Decision::Accepted));
    assert_eq!(
        result.caller_result(2).unwrap().status(),
        cache_types::trace::IoStatus::IoError
    );
    assert_eq!(result.evidence().outcome, Outcome::Passed);
    assert_eq!(result.evidence().terminal, Terminal::Drained);
}

#[test]
fn d01_test_controller_releases_one_held_control_after_both_old_owners_retire() {
    // This test, not trace v1, owns the held request. The cut has exactly one
    // fill with a live cache child, and one previously admitted origin writer.
    for fill_first in [true, false] {
        let mut events = warm(0, 1)[..6].to_vec();
        events.extend([
            write(2, 0, "42", false),
            invalidate(),
            r#"{"event":"cancel_io","io":"2"}"#.to_owned(),
            cache_visible(false),
        ]);
        let mut retired = [false; 2];
        let mut held = Some(discard(3, 0, 1));
        let mut issued = 0;
        let order = if fill_first { [0, 1] } else { [1, 0] };
        for step in 0..=3 {
            if step == 1 || step == 2 {
                if order[step - 1] == 0 {
                    events.extend([transfer(2, 0, 1), complete(2, "ok", 1)]);
                } else {
                    events.extend([
                        io(3, 2, "origin_write"),
                        transfer(3, 0, 1),
                        complete(3, "ok", 1),
                        mutation_commit(2, 3),
                    ]);
                }
            }
            for (i, released) in retired.iter_mut().enumerate() {
                if !*released {
                    events.push(control("retire_request", i as u64 + 1));
                    let prefix = run_trace(&trace("41", &events));
                    assert!(prefix.evidence().violation.is_none());
                    let decision = prefix.decision(events.len() - 1).unwrap();
                    assert!(matches!(decision, Decision::Accepted | Decision::Pending));
                    *released = decision == Decision::Accepted;
                }
            }
            if retired == [true, true]
                && let Some(request) = held.take()
            {
                events.extend([request, io(4, 3, "origin_discard")]);
                issued += 1;
                let prefix = run_trace(&trace("41", &events));
                assert_eq!(prefix.decision(events.len() - 1), Some(Decision::Accepted));
            }
            assert_eq!(issued, usize::from(step >= 2));
        }
        events.extend([
            complete(4, "io_error", 0),
            mutation_commit(3, 4),
            control("retire_request", 3),
            cache_visible(false),
        ]);
        let result = run_trace(&trace("41", &events));
        assert_eq!(result.evidence().outcome, Outcome::Passed);
        assert_eq!(result.evidence().terminal, Terminal::Drained);
        assert_eq!(result.caller_result(3).unwrap().reported(), 0);
        assert_eq!(
            result.caller_result(3).unwrap().status(),
            cache_types::trace::IoStatus::IoError
        );
    }
}

#[test]
fn d01_cold_resume_cannot_certify_that_old_fill_sources_are_retired() {
    // A source read completed, but its parent still owns a usable buffer.
    let mut events = warm(0, 1)[..5].to_vec();
    events.extend([invalidate(), resume()]);
    let prefix = run_trace(&trace("41", &events));
    assert_eq!(prefix.evidence().pending_ios, 0);
    assert_eq!(prefix.decision(6), Some(Decision::Accepted));
    events.extend([
        cache_io(2, 1, Some(1)),
        transfer(2, 0, 1),
        complete(2, "ok", 1),
        publish(2),
        cache_visible(false),
    ]);
    let result = run_trace(&trace("41", &events));
    assert_eq!(result.decision(7), Some(Decision::Accepted));
    assert_eq!(result.decision(10), Some(Decision::Rejected));
    assert_eq!(result.evidence().outcome, Outcome::Passed);

    // Retiring the producer instead closes the late-child path. Do this
    // before changing ownership, not after observing an empty I/O queue.
    events.truncate(6);
    events.extend([
        control("retire_request", 1),
        resume(),
        cache_io(2, 1, Some(1)),
    ]);
    let retired = run_trace(&trace("41", &events));
    assert_eq!(retired.decision(6), Some(Decision::Accepted));
    assert_eq!(retired.decision(7), Some(Decision::Accepted));
    let violation = retired.evidence().violation.as_ref().unwrap();
    assert_eq!(violation.event_index, 8);
    assert_eq!(violation.code, ViolationCode::InvalidPhase);
}

#[test]
fn d01_deferred_mutation_must_precede_admission_of_a_dependent_flush() {
    use cache_types::trace::IoStatus;
    // The external caller ordered this mutation before the flush. In the
    // counterexample only lower dispatch waits. The reference cannot recover
    // ordering that the caller omitted from the parent admission sequence.
    for (request, target, result, reported, visible, known) in [
        (
            write(1, 0, "4243", false),
            "origin_write",
            "io_error",
            0,
            "4241",
            "11",
        ),
        (discard(1, 0, 1), "origin_discard", "ok", 1, "0041", "01"),
    ] {
        for early in [true, false] {
            let mut events = vec![invalidate()];
            let flush = control("flush_submit", 2);
            if early {
                events.extend([flush, request.clone()]);
            } else {
                events.extend([request.clone(), flush]);
            }
            events.extend([
                io(1, 1, target),
                transfer(1, 0, 1),
                complete(1, result, reported),
                mutation_commit(1, 1),
                origin(visible, known),
                io(2, 2, "origin_flush"),
            ]);
            let at = events.len();
            let mut no_persist = events.clone();
            no_persist.extend([
                complete(2, "ok", 0),
                mutation_commit(2, 2),
                power_loss(),
                origin("4141", "11"),
            ]);
            let r = run_trace(&trace("4141", &no_persist));
            assert_eq!(r.decision(at - 1), Some(Decision::Accepted));
            let mutation = r.caller_result(1).unwrap();
            assert_eq!(mutation.reported(), reported);
            let expected_status = if result == "ok" {
                IoStatus::Ok
            } else {
                IoStatus::IoError
            };
            assert_eq!(mutation.status(), expected_status);
            if early {
                assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
                assert_eq!(r.evidence().terminal, Terminal::PowerLoss);
                assert_eq!(r.caller_result(2).unwrap().status(), IoStatus::Ok);
                continue;
            }
            let failure = r.evidence().violation.as_ref().unwrap();
            assert_eq!(failure.event_index, at as u64);
            assert_eq!(failure.code, ViolationCode::FlushNotDurable);
            events.extend([
                persist(1, 0, 1),
                complete(2, "ok", 0),
                mutation_commit(2, 2),
                power_loss(),
                origin(visible, known),
            ]);
            let good = run_trace(&trace("4141", &events));
            assert_eq!(
                good.evidence().outcome,
                Outcome::Passed,
                "{:?}",
                good.evidence()
            );
            assert_eq!(good.evidence().terminal, Terminal::PowerLoss);
        }
    }
}

#[test]
fn d01_withdrawing_one_change_cannot_release_another_changes_flush() {
    // A is already admitted. B is held outside the model. The caller has
    // ordered the flush after both. Only a pre-admission withdrawal removes B.
    for withdraw in [true, false] {
        let mut events = vec![
            write(1, 0, "42", false),
            io(1, 1, "origin_write"),
            transfer(1, 0, 1),
            invalidate(),
        ];
        if !withdraw {
            events.extend([
                discard(2, 1, 1),
                io(2, 2, "origin_discard"),
                transfer(2, 0, 1),
                r#"{"event":"cancel_io","io":"2"}"#.into(),
            ]);
        }
        let start = events.len();
        events.extend([
            control("flush_submit", 3),
            io(3, 3, "origin_flush"),
            complete(1, "ok", 1),
            mutation_commit(1, 1),
            persist(1, 0, 1),
            io(4, 3, "origin_flush"),
        ]);
        let gate = run_trace(&trace("4141", &events));
        assert_eq!(gate.evidence().violation, None);
        assert_eq!(gate.decision(start + 1), Some(Decision::Pending));
        let flush_io = if withdraw {
            assert_eq!(gate.decision(start + 5), Some(Decision::Accepted));
            4
        } else {
            assert_eq!(gate.decision(start + 5), Some(Decision::Pending));
            events.extend([
                complete(2, "cancelled", 0),
                mutation_commit(2, 2),
                io(5, 3, "origin_flush"),
            ]);
            // A cancelled completion reporting zero cannot undo a transfer.
            let mut missing = events.clone();
            missing.push(complete(5, "ok", 0));
            let bad = run_trace(&trace("4141", &missing));
            let violation = bad.evidence().violation.as_ref().unwrap();
            assert_eq!(violation.code, ViolationCode::FlushNotDurable);
            assert_eq!(violation.event_index, missing.len() as u64 - 1);
            events.push(persist(2, 0, 1));
            5
        };
        events.extend([
            complete(flush_io, "ok", 0),
            mutation_commit(3, flush_io),
            power_loss(),
            if withdraw {
                origin("4241", "11")
            } else {
                origin("4200", "10")
            },
        ]);
        let r = run_trace(&trace("4141", &events));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
        assert_eq!(r.evidence().terminal, Terminal::PowerLoss);
        assert_eq!(r.caller_result(2).is_none(), withdraw);
        if let Some(cancelled) = r.caller_result(2) {
            assert_eq!(cancelled.status(), cache_types::trace::IoStatus::Cancelled);
            assert_eq!(cancelled.reported(), 0);
        }
    }
}

#[test]
fn d01_old_producer_can_displace_a_fresh_fill_after_the_last_hit_drains() {
    // Cancel the old producer after its source has sampled A. No child remains
    // in flight when B becomes authoritative and the session resumes cold.
    let mut stopped = warm(0, 1)[..5].to_vec();
    stopped.extend([
        control("cancel_request", 1),
        invalidate(),
        write(2, 0, "42", false),
        io(2, 2, "origin_write"),
        transfer(2, 0, 1),
        complete(2, "ok", 1),
        mutation_commit(2, 2),
        control("retire_request", 2),
    ]);
    for retire_source in [false, true] {
        let mut events = stopped.clone();
        if retire_source {
            events.push(control("retire_request", 1));
        }
        let restart = events.len();
        events.extend([
            resume(),
            bind(0),
            fill(3, 0),
            io(3, 3, "origin_read"),
            transfer(3, 0, 1),
            complete(3, "ok", 1),
            cache_io(4, 3, Some(3)),
            transfer(4, 0, 1),
            complete(4, "ok", 1),
            publish(4),
            control("retire_request", 3),
            cache_visible(true),
            read(4, 0, 1),
            cache_io(5, 4, None),
            transfer(5, 0, 1),
        ]);
        if !retire_source {
            events.push(cache_io(6, 1, Some(1)));
            let busy = run_trace(&trace("41", &events));
            assert_eq!(busy.decision(events.len() - 1), Some(Decision::Pending));
        }
        events.extend([
            complete(5, "ok", 1),
            commit(4, 5),
            assert_read(4, "42", "1"),
            control("retire_request", 4),
            cache_visible(true),
        ]);
        let fresh = run_trace(&trace("41", &events));
        assert_eq!(fresh.evidence().violation, None);
        assert_eq!(fresh.decision(restart), Some(Decision::Accepted));
        assert_eq!(fresh.evidence().pending_ios, 0);
        if retire_source {
            assert_eq!(fresh.evidence().terminal, Terminal::Drained);
            assert_eq!(fresh.decision(restart - 1), Some(Decision::Accepted));
        }
        let late = events.len();
        events.push(cache_io(7, 1, Some(1)));
        if retire_source {
            let blocked = run_trace(&trace("41", &events));
            let v = blocked.evidence().violation.as_ref().unwrap();
            assert_eq!(v.code, ViolationCode::InvalidPhase);
            assert_eq!(v.event_index, late as u64);
            continue;
        }
        events.extend([
            cache_visible(false),
            transfer(7, 0, 1),
            complete(7, "ok", 1),
            publish(7),
            cache_visible(false),
            control("retire_request", 1),
            assert_read(4, "42", "1"),
        ]);
        let input = trace("41", &events);
        let r = run_trace(&input);
        assert_eq!(r.decision(late), Some(Decision::Accepted));
        assert_eq!(r.decision(late + 4), Some(Decision::Rejected));
        assert_eq!(r.origin()[0].value(), b'B');
        assert_eq!(r.evidence().outcome, Outcome::Passed);
        assert_eq!(r.evidence().terminal, Terminal::Drained);
        let bad = run_trace_with_fault(&input, Fault::StaleFill);
        let v = bad.evidence().violation.as_ref().unwrap();
        assert_eq!(v.code, ViolationCode::StalePublication);
        assert_eq!(v.event_index, (late + 4) as u64);
    }
}

#[test]
fn d01_old_hit_and_unforwarded_writer_have_different_drain_points() {
    let mut events = warm(0, 1);
    events.extend([
        read(2, 0, 1),
        cache_io(3, 2, None),
        transfer(3, 0, 1),
        invalidate(),
        fill(3, 0),
        bind(0),
        complete(3, "ok", 1),
        commit(2, 3),
        io(4, 2, "origin_read"),
        transfer(4, 0, 1),
        complete(4, "ok", 1),
        commit(2, 4),
        assert_read(2, "41", "1"),
        // A reserved writer can block re-entry even with no issued child.
        write(4, 0, "42", false),
        resume(),
    ]);
    let prefix = run_trace(&trace("41", &events));
    assert_eq!(prefix.decision(13), Some(Decision::Rejected));
    assert_eq!(prefix.decision(14), Some(Decision::Pending));
    assert_eq!(prefix.decision(16), Some(Decision::Rejected));
    assert_eq!(prefix.decision(20), Some(Decision::Accepted));
    assert_eq!(prefix.evidence().pending_ios, 0);
    assert_eq!(prefix.decision(23), Some(Decision::Pending));
    events.extend([
        control("flush_submit", 5),
        io(5, 5, "origin_flush"),
        io(6, 4, "origin_write"),
        transfer(6, 0, 1),
        complete(6, "ok", 1),
        mutation_commit(4, 6),
        io(7, 5, "origin_flush"),
        persist(6, 0, 1),
        complete(7, "ok", 0),
        mutation_commit(5, 7),
        resume(),
        cache_visible(false),
    ]);
    let result = run_trace(&trace("41", &events));
    assert_eq!(result.decision(25), Some(Decision::Pending));
    assert_eq!(result.decision(30), Some(Decision::Accepted));
    assert_eq!(result.decision(34), Some(Decision::Accepted));
    assert_eq!(result.evidence().outcome, Outcome::Passed);
    assert_eq!(result.evidence().terminal, Terminal::Drained);
}

#[test]
fn d01_invalidations_are_not_counted_stop_owners() {
    // The two stop owners are hypothetical. The NTFS trace only shows
    // repeated callbacks. Trace v1 has no owner ID on resume_cache.
    let mut stopped = warm(0, 1);
    stopped.extend([control("retire_request", 1), invalidate(), invalidate()]);
    let cut = stopped.len();

    // A releases its stop while B still needs the gate closed.
    let mut early = stopped.clone();
    early.extend([
        resume(),
        fill(2, 0),
        io(3, 2, "origin_read"),
        transfer(3, 0, 1),
        complete(3, "ok", 1),
        cache_io(4, 2, Some(3)),
    ]);
    let exposed = run_trace(&trace("41", &early));
    assert_eq!(exposed.decision(cut), Some(Decision::Accepted));
    assert_eq!(exposed.decision(cut + 1), Some(Decision::Accepted));
    assert_eq!(exposed.decision(cut + 5), Some(Decision::Accepted));
    assert_eq!(exposed.evidence().pending_ios, 1);

    // Another stop cannot revoke the physical write that was admitted.
    early.extend([
        invalidate(),
        bind(0),
        transfer(4, 0, 1),
        complete(4, "ok", 1),
        publish(4),
        control("retire_request", 2),
        cache_visible(false),
    ]);
    let late = run_trace(&trace("41", &early));
    assert_eq!(late.decision(cut + 7), Some(Decision::Pending));
    assert_eq!(late.decision(cut + 10), Some(Decision::Rejected));
    assert_eq!(late.evidence().outcome, Outcome::Passed);
    assert_eq!(late.evidence().terminal, Terminal::Drained);

    // Withhold resume until both owners have released. Origin reads still work.
    stopped.extend([
        fill(2, 0),
        control("retire_request", 2),
        read(3, 0, 1),
        io(3, 3, "origin_read"),
        transfer(3, 0, 1),
        complete(3, "ok", 1),
        commit(3, 3),
        assert_read(3, "41", "1"),
        resume(),
        cache_visible(false),
        fill(4, 0),
        control("retire_request", 4),
    ]);
    let held = run_trace(&trace("41", &stopped));
    assert_eq!(held.decision(cut), Some(Decision::Rejected));
    assert_eq!(held.decision(cut + 8), Some(Decision::Accepted));
    assert_eq!(held.decision(cut + 10), Some(Decision::Accepted));
    assert_eq!(held.evidence().outcome, Outcome::Passed);
    assert_eq!(held.evidence().terminal, Terminal::Drained);
}

#[test]
fn d01_control_waits_for_two_stops_hit_result_and_actual_lease_release() {
    use cache_model::completion::{CompletionQueue, QueueError};
    use std::sync::Arc;

    #[derive(Clone, Copy, Debug)]
    enum Release {
        Stop(usize),
        Result,
        Lease,
    }
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Exit {
        Cancel,
        Teardown,
    }

    // The test owns one held control outside trace v1. F06 decides when the
    // old read can retire. F03 owns the stop notifications and final reply.
    fn schedule(order: [Release; 4], interrupt: Option<(usize, Exit)>) {
        let mut events = warm(0, 1);
        events.extend([
            control("retire_request", 1),
            read(2, 0, 1),
            cache_io(3, 2, None),
            transfer(3, 0, 1), // old hit sampled 41, still owns its slot
            write(3, 0, "42", false),
            io(4, 3, "origin_write"),
            transfer(4, 0, 1),
            complete(4, "ok", 1),
            mutation_commit(3, 4),
            control("retire_request", 3),
            invalidate(),
            invalidate(),
            io(5, 2, "origin_read"),
            transfer(5, 0, 1),
            complete(5, "ok", 1), // fallback 42 ready, caller not committed
        ]);
        let mut queue = CompletionQueue::new();
        let stops = [0, 1].map(|id| queue.reserve(Arc::from([id])).unwrap());
        let reply = queue.reserve(Arc::from([4])).unwrap();
        let mut outstanding = [true; 2];
        let mut retired = false;
        let mut held = Some(discard(4, 0, 1));
        let mut issued = 0;
        let mut replies = 0;

        // Four release points in any order. An interrupt can also win just
        // before the final claim (4) or arrive after forwarding (5).
        for step in 0..=5 {
            if (1..=4).contains(&step) {
                match order[step - 1] {
                    Release::Stop(i) => {
                        let owner = queue.deliver(stops[i]).unwrap();
                        assert_eq!(&*owner.payload, &[i as u8]);
                        outstanding[i] = false;
                        assert_eq!(
                            queue.deliver(stops[i]).unwrap_err(),
                            QueueError::UnknownToken
                        );
                    }
                    Release::Result => {
                        events.extend([commit(2, 5), assert_read(2, "42", "1")]);
                    }
                    Release::Lease => events.push(complete(3, "ok", 1)),
                }
            }
            if !retired {
                events.push(control("retire_request", 2));
                let r = run_trace(&trace("41", &events));
                assert!(r.evidence().violation.is_none());
                let decision = r.decision(events.len() - 1).unwrap();
                assert!(matches!(decision, Decision::Accepted | Decision::Pending));
                retired = decision == Decision::Accepted;
            }
            if let Some((at, cause)) = interrupt
                && at == step
            {
                if cause == Exit::Cancel {
                    queue.request_cancel(reply).unwrap();
                    if issued != 0 {
                        events.push(r#"{"event":"cancel_io","io":"6"}"#.to_owned());
                    }
                }
                if held.take().is_some() {
                    let result = queue.deliver(reply).unwrap();
                    assert_eq!(result.cancel_requested, cause == Exit::Cancel);
                    replies += 1;
                }
            }
            // Recheck immediately to expose a repeated claim or a stale wake.
            for _ in 0..2 {
                if retired
                    && outstanding == [false, false]
                    && let Some(request) = held.take()
                {
                    events.extend([request, io(6, 4, "origin_discard")]);
                    issued += 1;
                    assert_eq!(issued, 1, "duplicate lower submission");
                }
            }
            // Use the position in the schedule as the independent expectation.
            let denied = interrupt.is_some_and(|(at, _)| at <= step && at <= 4);
            assert_eq!(
                issued,
                usize::from(step >= 4 && !denied),
                "{order:?} {interrupt:?} step {step}"
            );
            assert_eq!(
                replies,
                usize::from(denied),
                "wrong completion owner {interrupt:?} at {step}"
            );
            if issued != 0 {
                let lower = run_trace(&trace("41", &events));
                assert!(lower.evidence().violation.is_none());
                assert!(lower.caller_result(4).is_none());
                assert_eq!(lower.evidence().pending_ios, 1);
            }
        }
        assert!(retired && outstanding == [false, false]);
        if issued != 0 {
            events.extend([
                complete(6, "io_error", 0),
                mutation_commit(4, 6),
                control("retire_request", 4),
            ]);
        }
        events.extend([assert_read(2, "42", "1"), cache_visible(false)]);
        let result = run_trace(&trace("41", &events));
        assert_eq!(
            result.evidence().outcome,
            Outcome::Passed,
            "{:?}",
            result.evidence()
        );
        assert_eq!(result.evidence().terminal, Terminal::Drained);
        if let Some(lower) = result.caller_result(4) {
            assert_eq!(issued, 1);
            assert_eq!(lower.status(), cache_types::trace::IoStatus::IoError);
            assert_eq!(lower.reported(), 0);
            let delivered = queue.deliver(reply).unwrap();
            assert_eq!(
                delivered.cancel_requested,
                interrupt == Some((5, Exit::Cancel))
            );
            replies += 1;
        } else {
            assert_eq!(issued, 0);
        }
        assert_eq!(replies, 1);
        assert_eq!(queue.deliver(reply).unwrap_err(), QueueError::UnknownToken);
        assert_eq!(queue.request_cancel(reply), Err(QueueError::UnknownToken));
    }

    // Pick the next remaining event at each position, covering 4! orders.
    for a in 0..4 {
        for b in 1..4 {
            for c in 2..4 {
                use Release::{Lease, Result, Stop};
                let mut order = [Stop(0), Stop(1), Result, Lease];
                order.swap(0, a);
                order.swap(1, b);
                order.swap(2, c);
                schedule(order, None);
                for at in 0..=5 {
                    schedule(order, Some((at, Exit::Cancel)));
                    schedule(order, Some((at, Exit::Teardown)));
                }
            }
        }
    }
}

#[test]
fn mutation_child_reservation_survives_shared_cache_children_and_retry_uses_new_id() {
    let mut events = warm(0, 1);
    events.extend([control("retire_request", 1), write(2, 0, "", false)]);
    for id in 3..=1025 {
        events.extend([read(id, 0, 0), cache_io(id, id, None)]);
    }
    let at = events.len();
    events.extend([
        io(2000, 3, "origin_read"),
        io(2001, 2, "origin_write"),
        io(2002, 3, "origin_read"),
        complete(3, "ok", 0),
        io(2003, 3, "origin_read"),
    ]);
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(at - 1), Some(Decision::Accepted));
    assert_eq!(r.decision(at), Some(Decision::Pending));
    assert_eq!(r.decision(at + 1), Some(Decision::Accepted));
    assert_eq!(r.decision(at + 2), Some(Decision::Pending));
    assert_eq!(r.decision(at + 4), Some(Decision::Accepted));
    assert_eq!(r.evidence().pending_ios, 1024);
}

#[test]
fn cache_sources_must_be_complete_successful_and_known_and_cache_coverage_is_separate() {
    let mut events = warm(0, 2)[..4].to_vec();
    events.extend([
        cache_io(2, 1, Some(1)),
        complete(1, "ok", 2),
        cache_io(3, 1, Some(1)),
        transfer(3, 0, 1),
        complete(3, "ok", 2),
        publish(3),
    ]);
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(4), Some(Decision::Pending));
    assert_eq!(r.decision(6), Some(Decision::Accepted));
    assert_eq!(r.decision(9), Some(Decision::Rejected));
    for completion in [complete(1, "io_error", 2), complete(1, "ok", 1)] {
        let mut events = warm(0, 2)[..4].to_vec();
        events.extend([completion, cache_io(2, 1, Some(1))]);
        let r = run_trace(&trace("4141", &events));
        assert_eq!(r.decision(5), Some(Decision::Rejected));
        assert_eq!(r.evidence().violation, None);
    }
    let events = vec![
        discard(1, 0, 1),
        io(1, 1, "origin_discard"),
        transfer(1, 0, 1),
        complete(1, "ok", 1),
        bind(0),
        fill(2, 0),
        io(2, 2, "origin_read"),
        transfer(2, 0, 1),
        complete(2, "ok", 1),
        cache_io(3, 2, Some(2)),
    ];
    let r = run_trace(&trace("41", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.decision(9), Some(Decision::Rejected));
}

#[test]
fn hit_final_validation_detects_mutation_or_rebind_after_actual_read_completion() {
    for mutate in [true, false] {
        let mut events = warm(0, 1);
        events.extend([
            read(2, 0, 1),
            cache_io(3, 2, None),
            transfer(3, 0, 1),
            complete(3, "ok", 1),
        ]);
        if mutate {
            events.extend([
                write(3, 0, "42", false),
                io(4, 3, "origin_write"),
                transfer(4, 0, 1),
                complete(4, "ok", 1),
                mutation_commit(3, 4),
            ]);
        } else {
            events.push(bind(0));
        }
        let at = events.len();
        events.extend([
            commit(2, 3),
            io(5, 2, "origin_read"),
            transfer(5, 0, 1),
            complete(5, "ok", 1),
            commit(2, 5),
            assert_read(2, if mutate { "42" } else { "41" }, "1"),
        ]);
        let r = run_trace(&trace("41", &events));
        assert_eq!(r.decision(at), Some(Decision::Rejected));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    }
}

#[test]
fn duplicate_publish_is_semantic_and_cross_line_hit_falls_back() {
    let mut events = warm(0, 1);
    events.push(publish(2));
    let r = run_trace(&trace("41", &events));
    assert_eq!(
        r.evidence().violation.as_ref().unwrap().code,
        ViolationCode::InvalidPhase
    );
    let mut events = warm(0, 4096);
    events.extend([
        read(2, 4095, 2),
        cache_io(3, 2, None),
        io(4, 2, "origin_read"),
        transfer(4, 0, 2),
        complete(4, "ok", 2),
        commit(2, 4),
        assert_read(2, "4141", "11"),
    ]);
    let r = run_trace(&trace(&"41".repeat(4097), &events));
    assert_eq!(r.decision(10), Some(Decision::Rejected));
    assert_eq!(r.evidence().outcome, Outcome::Passed);
}

#[test]
fn evidence_counts_evaluation_points_and_stops_before_later_stages() {
    use cache_types::evidence::Check;
    let cases = [
        (
            vec![read(1, 0, 1), io(1, 1, "origin_read")],
            Fault::None,
            Outcome::Inconclusive,
            Terminal::Pending,
            None,
            [(0, 0), (0, 0), (1, 0), (0, 0), (0, 0), (0, 0)],
        ),
        (
            vec![read(1, 0, 1), io(1, 1, "origin_read"), complete(1, "ok", 1)],
            Fault::None,
            Outcome::Failed,
            Terminal::Stopped,
            Some(ViolationCode::ReadReportedUnsampled),
            [(0, 1), (0, 0), (1, 0), (0, 0), (0, 0), (0, 0)],
        ),
        (
            vec![
                write(1, 0, "42", true),
                io(1, 1, "origin_write"),
                transfer(1, 0, 1),
                complete(1, "ok", 1),
            ],
            Fault::None,
            Outcome::Failed,
            Terminal::Stopped,
            Some(ViolationCode::FuaNotDurable),
            [(1, 0), (0, 0), (1, 0), (0, 1), (0, 0), (0, 0)],
        ),
        (
            vec![
                write(1, 0, "42", false),
                io(1, 1, "origin_write"),
                mutation_commit(1, 1),
            ],
            Fault::EarlyAck,
            Outcome::Failed,
            Terminal::Stopped,
            Some(ViolationCode::EarlyAck),
            [(0, 1), (0, 0), (1, 0), (0, 0), (0, 0), (0, 0)],
        ),
        (
            vec![write(1, 0, "42", false), power_loss(), origin("42", "1")],
            Fault::None,
            Outcome::Failed,
            Terminal::Stopped,
            Some(ViolationCode::AssertOrigin),
            [(0, 0), (0, 0), (0, 0), (0, 0), (0, 1), (0, 0)],
        ),
    ];
    for (events, fault, outcome, terminal, code, checks) in cases {
        let result = run_trace_with_fault(&trace("41", &events), fault);
        let report = result.evidence();
        assert_eq!(report.outcome, outcome, "{report:?}");
        assert_eq!(report.terminal, terminal);
        assert_eq!(report.violation.as_ref().map(|v| v.code), code);
        assert_eq!(
            report.checks,
            checks.map(|(passed, failed)| Check { passed, failed })
        );
        assert_eq!(report.events_executed, events.len() as u64);
        assert_eq!(
            parse_evidence(&encode_evidence(report).unwrap()).unwrap(),
            *report
        );
        if code == Some(ViolationCode::AssertOrigin) {
            assert_eq!(report.abandoned_requests, 1);
            assert_eq!(report.abandoned_ios, 0);
            assert_eq!(report.pending_requests, 0);
            assert_eq!(report.meaningful_observations(), 0);
        }
    }
}

#[test]
fn retained_guard_counts_once_after_each_successful_nonassert_event() {
    let mut events = baseline();
    events.extend([
        control("retire_request", 1),
        invalidate(),
        resume(),
        power_loss(),
    ]);
    let result = run_trace(&trace("4141", &events));
    let report = result.evidence();
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
    assert_eq!(report.checks[Category::Ownership.index()].passed, 8);
    assert_eq!(report.checks[Category::OriginResults.index()].passed, 2);
    assert_eq!(report.checks[Category::Durability.index()].passed, 0);
    assert_eq!(report.meaningful_observations(), 10);
    assert_eq!(report.assertions_checked(), 1);
    assert_eq!(
        parse_evidence(&encode_evidence(report).unwrap()).unwrap(),
        *report
    );
}

#[test]
fn cache_counts_admission_publication_and_final_claim_as_separate_points() {
    let mut events = warm(0, 1);
    events.extend([
        read(2, 0, 1),
        cache_io(3, 2, None),
        transfer(3, 0, 1),
        complete(3, "ok", 1),
        commit(2, 3),
        assert_read(2, "41", "1"),
    ]);
    let result = run_trace(&trace("41", &events));
    let report = result.evidence();
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
    assert_eq!(report.checks[Category::Ownership.index()].passed, 5);
    assert_eq!(report.checks[Category::OriginResults.index()].passed, 1);
    assert_eq!(report.checks[Category::CacheLineage.index()].passed, 3);
    assert_eq!(report.meaningful_observations(), 9);
    assert_eq!(report.assertions_checked(), 1);
    assert_eq!(
        parse_evidence(&encode_evidence(report).unwrap()).unwrap(),
        *report
    );
}
