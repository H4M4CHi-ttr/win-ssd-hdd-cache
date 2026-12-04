use super::*;

const NORMAL: &str = include_str!("fixtures/a01-normal.json");
const PREPARED: &str = include_str!("fixtures/a02-prepared.json");
const UNCERTAIN: &str = include_str!("fixtures/a03-a04-uncertain.json");
const LIVE: &str = include_str!("fixtures/a06-live-ready.json");
const HUMAN: &str = include_str!("fixtures/a09-human-pending.json");

fn id(value: &str) -> Id {
    Id::try_from(value.to_owned()).unwrap()
}

fn data(json: &str) -> ResumeInput {
    serde_json::from_str(json).unwrap()
}

fn seal(input: &mut ResumeInput) {
    input.ledger.confirmed_revision = Some(input.ledger.events.last().map_or(0, |event| event.seq));
    input.ledger.confirmation = Some(LedgerConfirmation {
        plan: input.plan.clone(),
        events: input.ledger.events.clone(),
    });
}

fn append(input: &mut ResumeInput, actor: Actor, record: EventKind) -> Id {
    let seq = input.ledger.events.last().map_or(1, |event| event.seq + 1);
    let event_id = id(&format!("added-{seq}"));
    input.ledger.as_of = input.ledger.as_of.max(seq);
    input.ledger.events.push(Event {
        seq,
        id: event_id.clone(),
        at: seq,
        actor,
        evidence: id("synthetic-evidence"),
        record,
    });
    seal(input);
    event_id
}

fn before(input: &mut ResumeInput, record: impl Fn(&EventKind) -> bool) {
    let count = input
        .ledger
        .events
        .iter()
        .position(|event| record(&event.record))
        .unwrap();
    input.ledger.events.truncate(count);
    seal(input);
}

fn result(input: &ResumeInput) -> ResumeDecision {
    evaluate_resume(&input.plan, &input.approvals, &input.ledger)
}

fn reason(result: &ResumeDecision, code: ReasonCode) -> &Finding {
    result
        .findings
        .iter()
        .find(|finding| finding.code == code)
        .unwrap_or_else(|| panic!("missing {code:?}; got {:?}", result.findings))
}

fn attempt(key: &str) -> Attempt {
    Attempt {
        key: id(key),
        operation_id: id(&format!("attempt-{key}")),
        run: id("run"),
        target: id("alias"),
        arguments: id(&format!("args-{key}")),
    }
}

fn terminal(input: &mut ResumeInput, key: &str, outcome: TerminalOutcome, issuer_quiesced: bool) {
    append(
        input,
        Actor::HostObserver,
        EventKind::Terminal {
            key: id(key),
            operation_id: id(&format!("attempt-{key}")),
            outcome,
            issuer_quiesced,
        },
    );
}

fn live(input: &mut ResumeInput, attached: Option<bool>) {
    append(
        input,
        Actor::HostObserver,
        EventKind::Live {
            target: id("alias"),
            attached,
        },
    );
}

fn saved(input: &mut ResumeInput, baseline: Option<Id>) {
    append(
        input,
        Actor::HostObserver,
        EventKind::Saved {
            target: id("alias"),
            baseline,
        },
    );
}

fn release(input: &mut ResumeInput, generation: u64) {
    append(
        input,
        Actor::HolderObserver,
        EventKind::Released {
            target: id("alias"),
            instance: id("holder-1"),
            generation,
            requests_drained: true,
        },
    );
}

fn challenge(input: &ResumeInput) -> Challenge {
    input
        .ledger
        .events
        .iter()
        .find_map(|event| match &event.record {
            EventKind::ChallengeIssued { challenge } => Some(challenge.clone()),
            _ => None,
        })
        .unwrap()
}

fn reply(input: &mut ResumeInput, challenge: Challenge, entry: ManifestEntry) -> Id {
    append(
        input,
        Actor::GuestObserver,
        EventKind::GuestReply { challenge, entry },
    )
}

fn artifact(input: &mut ResumeInput, challenge: Challenge, entry: ManifestEntry) -> Id {
    append(
        input,
        Actor::HostObserver,
        EventKind::HostArtifact { challenge, entry },
    )
}

// This fixture-only comparison models two contenders observing the same immutable ledger snapshot.
fn synthetic_commit(input: &mut ResumeInput, proposal: &ProposedOperation) -> bool {
    if !result(input).proposals.contains(proposal) {
        return false;
    }
    let mut next = input.clone();
    append(
        &mut next,
        Actor::Ledger,
        EventKind::Reserved {
            attempt: Attempt {
                key: proposal.item.key.clone(),
                operation_id: proposal.operation_id.clone(),
                run: proposal.item.run.clone(),
                target: proposal.item.target.clone(),
                arguments: proposal.item.arguments.clone(),
            },
            approval_version: proposal.approval_version,
            expected_revision: proposal.expected_log_revision,
        },
    );
    if result(&next).examined_revision != proposal.expected_log_revision + 1 {
        return false;
    }
    *input = next;
    true
}

#[test]
fn a01_normal_reads_and_recovery_close() {
    let decision = evaluate_resume_json(NORMAL);
    assert_eq!(decision.decision, Decision::Closed);
    assert_eq!(decision.read_state, ReadState::ReadDone);
    assert_eq!(
        decision.read_completed,
        [id("file1"), id("file2"), id("file3")]
    );
    assert_eq!(decision.restore, ObservedState::Confirmed);
    assert_eq!(decision.metrics.reservation_events, 2);
    assert_eq!(decision.metrics.unresolved_reservations, 0);
    assert_eq!(decision.metrics.repeated_reservations, 0);
    assert_eq!(
        decision
            .operations
            .iter()
            .filter(|operation| operation.reserved.is_some())
            .count(),
        2
    );
    assert!(
        decision.proposals.is_empty()
            && decision.human_wait.is_none()
            && decision.read_work.is_none()
    );
}

#[test]
fn a02_prepared_restarts_with_same_approval() {
    let mut input = data(PREPARED);
    let decision = result(&input);
    assert_eq!(decision.decision, Decision::Progress);
    assert_eq!(decision.proposals.len(), 1);
    assert_eq!(
        decision.proposals[0].operation_id.as_str(),
        "attempt-attach"
    );
    assert_eq!(decision.proposals[0].expected_log_revision, 1);
    assert_eq!(decision.proposals[0].approval_version, 1);
    assert_eq!(decision, evaluate_resume_json(PREPARED));
    append(
        &mut input,
        Actor::HolderObserver,
        EventKind::NoHolder {
            target: id("alias"),
        },
    );
    saved(&mut input, Some(id("baseline")));
    live(&mut input, Some(false));
    assert_eq!(
        result(&input).decision,
        Decision::Progress,
        "baseline before dispatch cannot close"
    );
}

#[test]
fn a03_reserved_before_call_tracks_without_retry() {
    let mut input = data(UNCERTAIN);
    let decision = result(&input);
    assert_eq!(decision.decision, Decision::Track);
    assert!(decision.proposals.is_empty());
    assert_eq!(decision.metrics.unresolved_reservations, 1);
    assert_eq!(
        reason(&decision, ReasonCode::PendingRequest).evidence,
        [id("e2")]
    );
    append(
        &mut input,
        Actor::HostObserver,
        EventKind::RequestUnavailable {
            key: id("attach"),
            operation_id: id("attempt-attach"),
        },
    );
    assert_eq!(result(&input).decision, Decision::Hold);
}

#[test]
fn a04_lost_receipt_same_trace_until_independent_observations() {
    let uncertain = evaluate_resume_json(UNCERTAIN);
    let input = data(LIVE);
    let prefix = data(UNCERTAIN);
    assert_eq!(
        &input.ledger.events[..prefix.ledger.events.len()],
        prefix.ledger.events
    );
    assert_eq!(uncertain, result(&prefix));
    assert!(uncertain.proposals.is_empty());
    let verified = result(&input);
    assert_eq!(
        verified.read_work.unwrap().pending_items,
        [id("file1"), id("file2"), id("file3")]
    );
    let operation = &verified.operations[0];
    assert!(operation.receipts.is_empty());
    assert!(operation.terminal.is_some() && operation.postcondition.is_some());
}

#[test]
fn a05_competing_evaluators_and_argument_conflict() {
    let mut input = data(PREPARED);
    let first = result(&input).proposals.remove(0);
    let second = result(&input).proposals.remove(0);
    assert_eq!(first, second);
    assert!(synthetic_commit(&mut input, &first));
    assert!(!synthetic_commit(&mut input, &second));
    assert_eq!(result(&input).metrics.reservation_events, 1);
    let conflicting = Attempt {
        arguments: id("different"),
        ..attempt("attach")
    };
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: conflicting,
        },
    );
    let decision = result(&input);
    reason(&decision, ReasonCode::OperationConflict);
    assert_eq!(decision.decision, Decision::Hold);
    assert!(decision.proposals.is_empty());
}

#[test]
fn a06_stale_wrong_source_and_duplicate_responses_do_not_add_items() {
    let mut input = data(LIVE);
    let fresh = challenge(&input);
    let item = input.plan.manifest_entries[0].clone();
    let mut stale = Vec::new();
    for field in 0..7 {
        let mut wrong = fresh.clone();
        match field {
            0 => wrong.binding.run = id("old-run"),
            1 => wrong.binding.boot = id("old-boot"),
            2 => wrong.nonce = id("bad-nonce"),
            3 => wrong.binding.route_generation += 1,
            4 => wrong.binding.source = id("untrusted-source"),
            5 => wrong.binding.session = id("old-session"),
            _ => wrong.binding.manifest = id("other-manifest"),
        }
        stale.push(reply(&mut input, wrong, item.clone()));
    }
    assert!(result(&input).read_completed.is_empty());
    assert_eq!(
        result(&input)
            .findings
            .iter()
            .filter(|entry| entry.code == ReasonCode::StaleGuestEvidence)
            .count(),
        stale.len()
    );
    reply(&mut input, fresh.clone(), item.clone());
    reply(&mut input, fresh.clone(), item.clone());
    assert!(
        result(&input).read_completed.is_empty(),
        "guest alone is insufficient"
    );
    artifact(&mut input, fresh.clone(), item.clone());
    artifact(&mut input, fresh, item.clone());
    assert_eq!(result(&input).read_completed, [item.item]);
    let duplicate = input.ledger.events.last().unwrap().clone();
    let before = result(&input);
    input.ledger.events.push(duplicate);
    assert_eq!(
        result(&input),
        before,
        "exact event redelivery adds no evidence"
    );
}

#[test]
fn a07_lost_holder_pid_reuse_and_wrong_release_cannot_detach() {
    let mut input = data(LIVE);
    let claim = |kind| match kind {
        0 => EventKind::HolderLost {
            target: id("alias"),
            instance: id("holder-1"),
            generation: 1,
        },
        _ => EventKind::Holder {
            target: id("alias"),
            instance: id("holder-1"),
            generation: 2,
        },
    };
    append(&mut input, Actor::HolderObserver, claim(0));
    let mut reused = input.clone();
    append(&mut reused, Actor::HolderObserver, claim(1));
    reason(&result(&reused), ReasonCode::InvalidLedgerOrder);
    assert!(result(&reused).proposals.is_empty());
    release(&mut input, 2);
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("detach"),
        },
    );
    let decision = result(&input);
    assert_eq!(decision.decision, Decision::Hold);
    assert!(decision.proposals.is_empty() && decision.read_work.is_none());
    reason(&decision, ReasonCode::HolderUnconfirmed);
    reason(&decision, ReasonCode::ReleaseUnconfirmed);
    release(&mut input, 1);
    assert_eq!(
        result(&input).proposals[0].item.operation,
        OperationKind::Detach
    );
}

#[test]
fn a08_path_or_media_change_invalidates_old_route_and_challenge() {
    let mut input = data(LIVE);
    let original = challenge(&input);
    let mut another_device = input.plan.aliases[0].clone();
    another_device.id = id("replacement-alias");
    another_device.target.device = id("other-device");
    input.plan.aliases.push(another_device);
    let mut wrong = original.binding.clone();
    wrong.target = id("replacement-alias");
    wrong.route_generation = 2;
    append(
        &mut input,
        Actor::HostObserver,
        EventKind::Route { binding: wrong },
    );
    let decision = result(&input);
    reason(&decision, ReasonCode::RouteUnconfirmed);
    assert!(decision.read_work.is_none());
    let mut changed = original.binding.clone();
    changed.session = id("new-session");
    changed.route = id("new-route");
    changed.route_generation = 3;
    append(
        &mut input,
        Actor::HostObserver,
        EventKind::Route {
            binding: changed.clone(),
        },
    );
    assert!(result(&input).read_work.is_none());
    let entry = input.plan.manifest_entries[0].clone();
    reply(&mut input, original, entry);
    assert!(result(&input).read_completed.is_empty());
    let fresh = Challenge {
        nonce: id("nonce2"),
        generation: 2,
        binding: changed,
    };
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: fresh.clone(),
        },
    );
    assert_eq!(result(&input).read_work.unwrap().challenge, fresh);
}

#[test]
fn a09_three_reads_and_single_human_step_survive_two_resumes() {
    let before = evaluate_resume_json(HUMAN);
    assert_eq!(before.read_state, ReadState::ReadDone);
    assert_eq!(before.decision, Decision::WaitForHuman);
    assert_eq!(before.restore, ObservedState::Unavailable);
    assert_eq!(before.metrics.pending_human_steps, 1);
    assert_eq!(before.metrics.owner_responses, 1);
    assert_eq!(before.metrics.questions, 1);
    assert_eq!(before.metrics.renotifications, 0);
    assert!(before.proposals.is_empty() && before.read_work.is_none());
    let wait = before.human_wait.as_ref().unwrap();
    assert_eq!(wait.step.id, id("gui-step"));
    assert!(!wait.question_needed);
    assert_eq!(before, evaluate_resume_json(HUMAN));
    assert_eq!(before, evaluate_resume_json(HUMAN));
}

#[test]
fn a10_only_new_unique_independent_completions_count_during_wait() {
    let mut input = data(HUMAN);
    for work in ["artifact-audit", "log-audit", "artifact-audit"] {
        append(
            &mut input,
            Actor::IndependentWorker,
            EventKind::IndependentCompleted { work: id(work) },
        );
    }
    let decision = result(&input);
    let expected = [id("artifact-audit"), id("log-audit")];
    assert_eq!(decision.independent_completed, expected);
    assert_eq!(
        decision.metrics.independent_completed_while_waiting,
        expected
    );
    assert_eq!(decision.metrics.owner_responses, 1);
    assert_eq!(decision.metrics.questions, 1);
    assert!(decision.independent_available.is_empty());
    assert_eq!(decision.decision, Decision::WaitForHuman);
}

#[test]
fn a11_hash_length_or_count_mismatch_prevents_read_done_but_allows_cleanup() {
    for mismatch in ["hash", "length", "count"] {
        let mut input = data(LIVE);
        let fresh = challenge(&input);
        let manifest = input.plan.manifest_entries.clone();
        if mismatch == "count" {
            for entry in &manifest[..2] {
                reply(&mut input, fresh.clone(), entry.clone());
                artifact(&mut input, fresh.clone(), entry.clone());
            }
            append(
                &mut input,
                Actor::GuestObserver,
                EventKind::ReadSummary {
                    challenge: fresh,
                    manifest: id("manifest"),
                    count: 3,
                },
            );
        } else {
            let mut bad = manifest[0].clone();
            if mismatch == "hash" {
                bad.digest = id("wrong-digest");
            } else {
                bad.length += 1;
            }
            reply(&mut input, fresh, bad);
        }
        release(&mut input, 1);
        append(
            &mut input,
            Actor::Ledger,
            EventKind::Prepared {
                attempt: attempt("detach"),
            },
        );
        let decision = result(&input);
        assert_eq!(decision.read_state, ReadState::Failed);
        assert!(decision.read_work.is_none());
        reason(&decision, ReasonCode::ManifestMismatch);
        assert_eq!(decision.proposals[0].item.operation, OperationKind::Detach);
        assert!(synthetic_commit(&mut input, &decision.proposals[0]));
        terminal(&mut input, "detach", TerminalOutcome::Succeeded, true);
        live(&mut input, Some(false));
        saved(&mut input, Some(id("baseline")));
        let closed = result(&input);
        assert_eq!(closed.decision, Decision::Closed);
        assert_eq!(closed.read_state, ReadState::Failed);
        assert_eq!(closed.restore, ObservedState::Confirmed);
    }
}

#[test]
fn a12_corrupt_gap_sequence_tail_unavailable_and_wrong_actor_fail_closed() {
    let mut input = data(LIVE);
    input.ledger.events.remove(3);
    seal(&mut input);
    reason(&result(&input), ReasonCode::InvalidLedgerOrder);
    let mut input = data(LIVE);
    input.ledger.events[3].seq = 3;
    seal(&mut input);
    reason(&result(&input), ReasonCode::InvalidLedgerOrder);
    let malformed = &NORMAL[..NORMAL.trim_end().len() - 1];
    let invalid = evaluate_resume_json(malformed);
    assert_eq!(invalid.decision, Decision::Hold);
    reason(&invalid, ReasonCode::InvalidInput);
    let mut input = data(LIVE);
    live(&mut input, None);
    let unavailable = result(&input);
    assert_eq!(
        unavailable.live_attachment.state,
        ObservedState::Unavailable
    );
    assert_eq!(unavailable.decision, Decision::Hold);
    assert!(unavailable.read_work.is_none());
    let reply = input.plan.manifest_entries[0].clone();
    let fresh = challenge(&input);
    append(
        &mut input,
        Actor::Ledger,
        EventKind::GuestReply {
            challenge: fresh,
            entry: reply,
        },
    );
    reason(&result(&input), ReasonCode::WrongEvidenceActor);
}

#[test]
fn a13_delayed_attach_and_unquiesced_issuer_prevent_detach_and_recovery() {
    let mut input = data(LIVE);
    before(&mut input, |record| {
        matches!(record, EventKind::Terminal { .. })
    });
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("detach"),
        },
    );
    live(&mut input, Some(false));
    saved(&mut input, Some(id("baseline")));
    assert_eq!(result(&input).decision, Decision::Track);
    assert!(result(&input).proposals.is_empty());
    terminal(&mut input, "attach", TerminalOutcome::Succeeded, false);
    live(&mut input, Some(true));
    terminal(&mut input, "attach", TerminalOutcome::Succeeded, true);
    let decision = result(&input);
    assert!(decision.proposals.is_empty());
    assert_ne!(decision.decision, Decision::Closed);
    assert_eq!(decision.restore, ObservedState::Unconfirmed);
}

#[test]
fn a14_approval_scope_capacity_revocation_expiry_and_cleanup_are_separate() {
    let input = data(PREPARED);
    assert_eq!(result(&input).proposals.len(), 1);
    for (case, expected) in [
        ("outside", ReasonCode::ScopeMismatch),
        ("owner", ReasonCode::ScopeMismatch),
        ("capacity", ReasonCode::ApprovalLimit),
        ("bytes", ReasonCode::ApprovalLimit),
        ("revoked", ReasonCode::ApprovalRevoked),
        ("expired", ReasonCode::ApprovalExpired),
        ("stop", ReasonCode::ApprovalStopped),
    ] {
        let mut changed = input.clone();
        let approval = &mut changed.approvals[0];
        match case {
            "outside" => approval.targets = vec![id("unknown")],
            "owner" => approval.owner = id("different-owner"),
            "capacity" => approval.max_uses = 0,
            "bytes" => {
                changed.plan.operations[0].bytes = 1;
                seal(&mut changed);
            }
            "revoked" => approval.revoked_at = Some(20),
            "expired" => approval.expires_at = Some(20),
            _ => {
                append(
                    &mut changed,
                    Actor::ApprovalOwner,
                    EventKind::ApprovalStopped {
                        approval: id("connect"),
                        stop: id("owner-stop"),
                    },
                );
            }
        }
        let denied = result(&changed);
        let diagnostic = reason(&denied, expected);
        if case == "stop" {
            assert!(diagnostic.evidence.contains(&id("added-2")));
            assert_eq!(
                diagnostic.approval.as_ref().unwrap().statement,
                id("owner-message")
            );
        }
        assert!(denied.proposals.is_empty());
    }
    let mut recovery = data(LIVE);
    recovery
        .approvals
        .retain(|approval| approval.id != id("grant-detach"));
    release(&mut recovery, 1);
    append(
        &mut recovery,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("detach"),
        },
    );
    assert!(result(&recovery).proposals.is_empty());
    reason(&result(&recovery), ReasonCode::ApprovalMissing);
}

#[test]
fn supplement_checkpoint_detects_unknown_rollback_and_equal_revision_substitution() {
    let mut unknown = data(PREPARED);
    unknown.ledger.confirmed_revision = None;
    reason(&result(&unknown), ReasonCode::UnknownLedgerRevision);
    let mut rollback = data(UNCERTAIN);
    rollback.ledger.events.pop();
    let held = result(&rollback);
    assert!(held.proposals.is_empty());
    reason(&held, ReasonCode::LedgerRevisionMismatch);
    let mut changed = data(LIVE);
    changed.plan.manifest_entries[0].digest = id("other-hash");
    reason(&result(&changed), ReasonCode::LedgerContentMismatch);
    let mut edited = data(PREPARED);
    edited.ledger.events[0].evidence = id("substituted-proof");
    reason(&result(&edited), ReasonCode::LedgerContentMismatch);
}

#[test]
fn supplement_approval_revoked_after_reservation_retains_tracking_and_slot() {
    let mut input = data(UNCERTAIN);
    input.approvals[0].revoked_at = Some(10);
    assert_eq!(result(&input).decision, Decision::Track);
    assert_eq!(result(&input).metrics.unresolved_reservations, 1);
    terminal(&mut input, "attach", TerminalOutcome::NeverWillRun, true);
    assert!(result(&input).proposals.is_empty());
    assert_eq!(
        result(&input).operations[0].outcome,
        Some(TerminalOutcome::NeverWillRun)
    );
    assert_eq!(result(&input).metrics.reservation_events, 1);
}

#[test]
fn supplement_read_retires_nonce_and_preserves_verified_items_but_flags_conflict() {
    let mut input = data(LIVE);
    let original = challenge(&input);
    let entries = input.plan.manifest_entries.clone();
    let good = reply(&mut input, original.clone(), entries[0].clone());
    artifact(&mut input, original.clone(), entries[0].clone());
    let refreshed = Challenge {
        nonce: id("nonce2"),
        generation: 2,
        ..original.clone()
    };
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: refreshed.clone(),
        },
    );
    reply(&mut input, original.clone(), entries[0].clone());
    reply(&mut input, original.clone(), entries[1].clone());
    artifact(&mut input, original.clone(), entries[1].clone());
    assert_eq!(result(&input).read_completed, [entries[0].item.clone()]);
    assert_eq!(
        result(&input).read_work.unwrap().pending_items,
        [id("file2"), id("file3")]
    );
    let mut conflicting = entries[0].clone();
    conflicting.digest = id("divergent-digest");
    let bad = reply(&mut input, original, conflicting);
    let denied = result(&input);
    assert_eq!(denied.decision, Decision::Hold);
    assert_eq!(denied.read_state, ReadState::Failed);
    assert_eq!(
        reason(&denied, ReasonCode::ConflictingReadEvidence).evidence,
        [good, bad]
    );
}

#[test]
fn supplement_read_revoke_preserves_old_evidence_and_disallows_unproven_new_reads() {
    let mut input = data(LIVE);
    let fresh = challenge(&input);
    let entries = input.plan.manifest_entries.clone();
    reply(&mut input, fresh.clone(), entries[0].clone());
    input
        .approvals
        .iter_mut()
        .find(|approval| approval.id == id("grant-read"))
        .unwrap()
        .revoked_at = Some(9);
    reply(&mut input, fresh.clone(), entries[1].clone());
    artifact(&mut input, fresh.clone(), entries[1].clone());
    artifact(&mut input, fresh, entries[0].clone());
    let decision = result(&input);
    assert_eq!(decision.read_completed, [id("file1")]);
    assert!(decision.read_work.is_none());
    reason(&decision, ReasonCode::ApprovalRevoked);
}

#[test]
fn supplement_conflicting_id_keeps_evidence_and_holds() {
    let mut input = data(LIVE);
    let fresh = challenge(&input);
    let entry = input.plan.manifest_entries[0].clone();
    let good = reply(&mut input, fresh.clone(), entry.clone());
    let mut competing = input.ledger.events.last().unwrap().clone();
    let mut invalid = entry;
    invalid.length += 1;
    competing.record = EventKind::GuestReply {
        challenge: fresh,
        entry: invalid,
    };
    input.ledger.events.push(competing);
    let decision = result(&input);
    assert_eq!(decision.decision, Decision::Hold);
    assert_eq!(
        reason(&decision, ReasonCode::ConflictingEventId).evidence,
        [good]
    );
    assert!(decision.proposals.is_empty() && decision.read_work.is_none());
}

#[test]
fn supplement_alias_retry_and_cross_trial_conflicts_never_propose() {
    let mut input = data(UNCERTAIN);
    let mut alias = input.plan.aliases[0].clone();
    alias.id = id("alias2");
    input.plan.aliases.push(alias);
    let mut other = input.plan.operations[0].clone();
    other.run = id("other-trial");
    input.plan.run = other.run.clone();
    other.target = id("alias2");
    other.key = id("attach-again");
    input.plan.operations.push(other.clone());
    let try_again = Attempt {
        operation_id: id("fresh-operation-id"),
        key: other.key,
        run: other.run,
        arguments: other.arguments,
        target: other.target,
    };
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared { attempt: try_again },
    );
    assert_eq!(result(&input).decision, Decision::Track);
    terminal(&mut input, "attach", TerminalOutcome::Succeeded, true);
    let settled = result(&input);
    reason(&settled, ReasonCode::OperationConflict);
    assert!(
        settled.proposals.is_empty(),
        "same settled slot via alias and latest revision"
    );
}

#[test]
fn supplement_shared_last_approval_slot_and_new_version_use_one_reservation() {
    let mut input = data(PREPARED);
    let stale = result(&input).proposals.remove(0);
    let mut second_version = input.approvals[0].clone();
    second_version.version = 2;
    second_version.issued_at = 2;
    input.approvals.push(second_version);
    assert!(!synthetic_commit(&mut input, &stale));
    let current = result(&input).proposals.remove(0);
    assert_eq!(current.approval_version, 2);
    assert!(synthetic_commit(&mut input, &current));
    let mut different = input.plan.aliases[0].clone();
    different.id = id("remote-target");
    different.target.device = id("other-device");
    input.plan.aliases.push(different);
    for approval in &mut input.approvals {
        approval.targets.push(id("remote-target"));
    }
    let mut second = input.plan.operations[0].clone();
    second.run = id("other-trial");
    input.plan.run = second.run.clone();
    second.target = id("remote-target");
    input.plan.target = second.target.clone();
    second.key = id("second-attach");
    second.arguments = id("other-arguments");
    input.plan.operations.push(second.clone());
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: Attempt {
                key: second.key,
                run: second.run,
                target: second.target,
                arguments: second.arguments,
                operation_id: id("fresh-attempt"),
            },
        },
    );
    let denied = result(&input);
    reason(&denied, ReasonCode::ApprovalLimit);
    assert!(denied.proposals.is_empty());
    assert_eq!(denied.metrics.reservation_events, 1);
}

#[test]
fn supplement_bounded_json_and_typed_input() {
    let invalid = evaluate_resume_json(&" ".repeat(MAX_JSON_BYTES + 1));
    reason(&invalid, ReasonCode::InvalidInput);
    let mut input = data(PREPARED);
    input.ledger.events = vec![input.ledger.events[0].clone(); MAX_EVENTS + 1];
    reason(&result(&input), ReasonCode::InvalidInput);
    let injected = PREPARED.replacen(
        "\"kind\":\"prepared\"",
        "\"kind\":\"prepared\",\"command\":\"execute\"",
        1,
    );
    assert_ne!(PREPARED, injected);
    reason(&evaluate_resume_json(&injected), ReasonCode::InvalidInput);
}

fn add_stage(input: &mut ResumeInput) {
    input.plan.operations.push(PlanItem {
        key: id("stage"),
        run: id("run"),
        target: id("alias"),
        operation: OperationKind::Stage,
        arguments: id("args-stage"),
        approval: id("grant-stage"),
        bytes: 6,
    });
    input.approvals.push(Approval {
        id: id("grant-stage"),
        operations: vec![OperationKind::Stage],
        max_bytes: 6,
        ..input.approvals[0].clone()
    });
    seal(input);
}

#[test]
fn supplement_stage_requires_independent_verification_before_new_reads() {
    let mut input = data(LIVE);
    let original = challenge(&input);
    before(&mut input, |record| {
        matches!(record, EventKind::ChallengeIssued { .. })
    });
    add_stage(&mut input);
    input.plan.read_requires_staged.push(id("stage"));
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("stage"),
        },
    );
    let placement = result(&input).proposals.remove(0);
    assert_eq!(placement.item.operation, OperationKind::Stage);
    assert!(synthetic_commit(&mut input, &placement));
    append(
        &mut input,
        Actor::HostObserver,
        EventKind::Receipt {
            key: id("stage"),
            operation_id: id("attempt-stage"),
            request: id("stage-receipt"),
            completion: true,
        },
    );
    terminal(&mut input, "stage", TerminalOutcome::Succeeded, true);
    live(&mut input, Some(true));
    let fresh = Challenge {
        generation: 2,
        nonce: id("nonce2"),
        binding: Binding {
            route_generation: 2,
            ..original.binding
        },
    };
    append(
        &mut input,
        Actor::HostObserver,
        EventKind::Route {
            binding: fresh.binding.clone(),
        },
    );
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: fresh.clone(),
        },
    );
    let gated = result(&input);
    assert!(gated.read_work.is_none());
    reason(&gated, ReasonCode::StageUnconfirmed);
    append(
        &mut input,
        Actor::HostObserver,
        EventKind::Staged {
            key: id("stage"),
            operation_id: id("attempt-stage"),
            arguments: id("args-stage"),
        },
    );
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: Challenge {
                generation: 3,
                nonce: id("nonce3"),
                ..fresh
            },
        },
    );
    assert!(result(&input).read_work.is_some());
}

#[test]
fn supplement_manifest_fault_stops_new_placement_and_preserves_approved_cleanup() {
    let mut input = data(LIVE);
    add_stage(&mut input);
    let current = challenge(&input);
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ReadSummary {
            challenge: current,
            manifest: id("manifest"),
            count: 3,
        },
    );
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("stage"),
        },
    );
    assert!(result(&input).proposals.is_empty());
    reason(&result(&input), ReasonCode::TrialWorkStopped);
    release(&mut input, 1);
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("detach"),
        },
    );
    let cleanup = result(&input);
    assert_eq!(cleanup.proposals.len(), 1);
    assert_eq!(cleanup.proposals[0].item.operation, OperationKind::Detach);
}

#[test]
fn supplement_unavailable_query_cannot_authorize_prepared_attach() {
    let mut input = data(PREPARED);
    live(&mut input, None);
    let decision = result(&input);
    assert_eq!(decision.decision, Decision::Hold);
    assert!(decision.proposals.is_empty());
    reason(&decision, ReasonCode::LiveUnconfirmed);
}

#[test]
fn supplement_manual_recovery_requires_terminal_and_both_fresh_observations() {
    let mut input = data(HUMAN);
    saved(&mut input, Some(id("baseline")));
    let stale_live = result(&input);
    assert_ne!(stale_live.decision, Decision::Closed);
    reason(&stale_live, ReasonCode::LiveUnconfirmed);
    live(&mut input, Some(false));
    assert_eq!(result(&input).decision, Decision::Closed);

    let mut input = data(HUMAN);
    before(&mut input, |record| {
        matches!(record, EventKind::HumanResponded { .. })
    });
    append(
        &mut input,
        Actor::Human,
        EventKind::HumanResponded {
            step: id("gui-step"),
            operation_terminal: false,
        },
    );
    live(&mut input, Some(false));
    saved(&mut input, Some(id("baseline")));
    let unknown = result(&input);
    assert_eq!(unknown.decision, Decision::Hold);
    reason(&unknown, ReasonCode::HumanOutcomeUnconfirmed);
    append(
        &mut input,
        Actor::Human,
        EventKind::HumanResponded {
            step: id("gui-step"),
            operation_terminal: true,
        },
    );
    assert_ne!(result(&input).decision, Decision::Closed);
    live(&mut input, Some(false));
    saved(&mut input, Some(id("baseline")));
    assert_eq!(result(&input).decision, Decision::Closed);
}

#[test]
fn supplement_released_generation_redelivery_cannot_cover_later_attach() {
    let mut input = data(LIVE);
    release(&mut input, 1);
    let original_release = result(&input).holder.evidence.unwrap();
    live(&mut input, Some(false));
    let next = PlanItem {
        key: id("next-attach"),
        run: id("other-run"),
        arguments: id("next-args"),
        approval: id("next-approval"),
        ..input.plan.operations[0].clone()
    };
    input.plan.operations.push(next.clone());
    input.approvals.push(Approval {
        id: next.approval.clone(),
        ..input.approvals[0].clone()
    });
    let next_attempt = Attempt {
        key: next.key,
        run: next.run,
        arguments: next.arguments,
        target: next.target,
        operation_id: id("attempt-next-attach"),
    };
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: next_attempt.clone(),
        },
    );
    let expected_revision = input.ledger.confirmed_revision.unwrap();
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Reserved {
            attempt: next_attempt,
            expected_revision,
            approval_version: 1,
        },
    );
    terminal(&mut input, "next-attach", TerminalOutcome::Succeeded, true);
    live(&mut input, Some(true));
    release(&mut input, 1);
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("detach"),
        },
    );
    let decision = result(&input);
    assert_eq!(decision.holder.evidence, Some(original_release));
    reason(&decision, ReasonCode::ReleaseUnconfirmed);
    assert!(decision.proposals.is_empty());
}

#[test]
fn supplement_synthetic_commit_rejects_switch_at_same_checkpoint() {
    let mut input = data(PREPARED);
    let proposal = result(&input).proposals.remove(0);
    let mut switched = input.clone();
    switched.plan.aliases[0].target.device = id("replacement");
    assert!(!synthetic_commit(&mut switched, &proposal));
    reason(&result(&switched), ReasonCode::LedgerContentMismatch);
    switched.ledger.confirmation = None;
    assert!(!synthetic_commit(&mut switched, &proposal));
    let mut forged = proposal.clone();
    forged.canonical_target.range_length += 1;
    assert!(!synthetic_commit(&mut input, &forged));
    assert!(synthetic_commit(&mut input, &proposal));
}

#[test]
fn supplement_receipt_identifies_request_but_unquiesced_terminal_is_still_pending() {
    let mut input = data(UNCERTAIN);
    let receipt = append(
        &mut input,
        Actor::HostObserver,
        EventKind::Receipt {
            key: id("attach"),
            operation_id: id("attempt-attach"),
            request: id("external-request"),
            completion: false,
        },
    );
    terminal(&mut input, "attach", TerminalOutcome::Succeeded, false);
    let outcome = result(&input);
    assert_eq!(outcome.decision, Decision::Track);
    let operation = &outcome.operations[0];
    assert_eq!(
        operation.receipts,
        [RequestReceipt {
            request: id("external-request"),
            completion: false,
            evidence: receipt
        }]
    );
    assert!(!operation.issuer_quiesced);
    assert!(
        reason(&outcome, ReasonCode::PendingRequest)
            .evidence
            .contains(operation.terminal.as_ref().unwrap())
    );
}

#[test]
fn supplement_shared_read_or_manual_grants_cannot_also_reserve_side_effects() {
    let mut read = data(LIVE);
    add_stage(&mut read);
    read.plan.operations.last_mut().unwrap().approval = id("grant-read");
    read.approvals
        .iter_mut()
        .find(|grant| grant.id == id("grant-read"))
        .unwrap()
        .operations
        .push(OperationKind::Stage);
    append(
        &mut read,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("stage"),
        },
    );
    let denied = result(&read);
    reason(&denied, ReasonCode::ApprovalScopeUnsupported);
    assert!(denied.proposals.is_empty() && denied.read_work.is_none());
    assert!(result(&data(LIVE)).read_work.is_some());

    let mut manual = data(HUMAN);
    manual
        .plan
        .operations
        .iter_mut()
        .find(|item| item.key == id("restore"))
        .unwrap()
        .approval = id("grant-detach");
    manual
        .approvals
        .iter_mut()
        .find(|grant| grant.id == id("grant-detach"))
        .unwrap()
        .operations
        .push(OperationKind::Restore);
    seal(&mut manual);
    let refused = result(&manual);
    reason(&refused, ReasonCode::ApprovalScopeUnsupported);
    assert!(refused.proposals.is_empty() && refused.human_wait.is_none());
    assert!(result(&data(HUMAN)).human_wait.is_some());
}

#[test]
fn supplement_stale_summary_and_nonce_rollover_have_separate_effects() {
    let mut input = data(LIVE);
    let first = challenge(&input);
    let mut wrong = first.clone();
    wrong.binding.boot = id("foreign-boot");
    wrong.generation = 3;
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: wrong.clone(),
        },
    );
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ReadSummary {
            challenge: wrong,
            manifest: id("manifest"),
            count: 55,
        },
    );
    assert_eq!(result(&input).read_work.unwrap().challenge, first);

    let reused = Challenge {
        generation: 2,
        ..first.clone()
    };
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued { challenge: reused },
    );
    let entry = input.plan.manifest_entries[0].clone();
    reply(&mut input, first.clone(), entry.clone());
    artifact(&mut input, first.clone(), entry);
    let waiting = result(&input);
    assert!(waiting.read_work.is_none() && waiting.read_completed.is_empty());
    let fresh = Challenge {
        generation: 3,
        nonce: id("different-nonce"),
        ..first.clone()
    };
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: fresh.clone(),
        },
    );
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ReadSummary {
            challenge: first,
            manifest: id("manifest"),
            count: 55,
        },
    );
    let resumed = result(&input);
    assert_eq!(resumed.read_state, ReadState::Incomplete);
    assert_eq!(resumed.read_work.unwrap().challenge, fresh);
}

#[test]
fn supplement_wait_registration_does_not_authorize_notice_after_live_change() {
    let mut input = data(HUMAN);
    before(&mut input, |record| {
        matches!(record, EventKind::HumanNotice { .. })
    });
    assert!(result(&input).human_wait.unwrap().question_needed);

    live(&mut input, Some(true));
    let blocked = result(&input);
    assert_eq!(blocked.decision, Decision::Hold);
    assert!(!blocked.human_wait.unwrap().question_needed);
    let notice = EventKind::HumanNotice {
        step: id("gui-step"),
        renotification: false,
    };
    let mut unsafe_notice = input.clone();
    append(&mut unsafe_notice, Actor::Ledger, notice.clone());
    let rejected = result(&unsafe_notice);
    assert_eq!(rejected.decision, Decision::Hold);
    reason(&rejected, ReasonCode::LiveUnconfirmed);
    assert_eq!(rejected.metrics.questions, 0);

    live(&mut input, Some(false));
    saved(&mut input, None);
    assert!(result(&input).human_wait.unwrap().question_needed);
    append(&mut input, Actor::Ledger, notice);
    let tracked = result(&input);
    assert_eq!(tracked.metrics.questions, 1);
    assert!(!tracked.human_wait.unwrap().question_needed);
}

#[test]
fn supplement_unauthorized_advance_retires_old_challenge_before_new_approval() {
    let mut input = data(LIVE);
    let original = challenge(&input);
    let grant = input
        .approvals
        .iter_mut()
        .find(|grant| grant.id == id("grant-read"))
        .unwrap();
    grant.revoked_at = Some(8);
    let replacement = Approval {
        version: 2,
        issued_at: 9,
        revoked_at: None,
        ..grant.clone()
    };
    input.approvals.push(replacement);
    let denied_challenge = Challenge {
        generation: 2,
        nonce: id("new-during-revocation"),
        ..original.clone()
    };
    let denied_evidence = append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: denied_challenge.clone(),
        },
    );
    assert!(
        reason(&result(&input), ReasonCode::ApprovalRevoked)
            .evidence
            .contains(&denied_evidence)
    );

    let item = input.plan.manifest_entries[0].clone();
    let old_reply = reply(&mut input, original.clone(), item.clone());
    artifact(&mut input, original.clone(), item.clone());
    let still_blocked = result(&input);
    assert!(still_blocked.read_work.is_none() && still_blocked.read_completed.is_empty());
    assert!(
        still_blocked
            .findings
            .iter()
            .any(|finding| finding.code == ReasonCode::StaleGuestEvidence
                && finding.evidence.contains(&old_reply))
    );

    let mut reused_nonce = input.clone();
    append(
        &mut reused_nonce,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: Challenge {
                generation: 3,
                ..denied_challenge
            },
        },
    );
    assert!(result(&reused_nonce).read_work.is_none());

    let fresh = Challenge {
        generation: 3,
        nonce: id("new-with-approval"),
        ..original
    };
    append(
        &mut input,
        Actor::GuestObserver,
        EventKind::ChallengeIssued {
            challenge: fresh.clone(),
        },
    );
    let ready = result(&input).read_work.unwrap();
    assert_eq!(ready.challenge, fresh);
    assert_eq!(ready.approval_version, 2);
    reply(&mut input, fresh.clone(), item.clone());
    artifact(&mut input, fresh, item);
    assert_eq!(result(&input).read_completed, [id("file1")]);
}

#[test]
fn supplement_automatic_cleanup_uses_observations_after_manual_terminal() {
    let mut input = data(HUMAN);
    let prior_detach = input
        .plan
        .operations
        .iter()
        .find(|item| item.key == id("detach"))
        .unwrap();
    input.plan.operations.push(PlanItem {
        key: id("followup-detach"),
        arguments: id("args-followup-detach"),
        approval: id("followup"),
        ..prior_detach.clone()
    });
    input.approvals.push(Approval {
        id: id("followup"),
        operations: vec![OperationKind::Detach],
        ..input.approvals[0].clone()
    });
    before(&mut input, |record| {
        matches!(record, EventKind::HumanResponded { .. })
    });
    live(&mut input, Some(true));
    append(
        &mut input,
        Actor::Human,
        EventKind::HumanResponded {
            step: id("gui-step"),
            operation_terminal: true,
        },
    );
    append(
        &mut input,
        Actor::Ledger,
        EventKind::Prepared {
            attempt: attempt("followup-detach"),
        },
    );
    let blocked = result(&input);
    assert!(blocked.proposals.is_empty());
    reason(&blocked, ReasonCode::LiveUnconfirmed);
    live(&mut input, Some(true));
    assert_eq!(result(&input).proposals[0].item.key, id("followup-detach"));
}
