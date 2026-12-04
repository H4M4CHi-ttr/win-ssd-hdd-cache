#![forbid(unsafe_code)]
//! Pure reducer for a bounded synthetic resume ledger.
//!
//! The caller supplies the current authority checkpoint and provenance observations.
//! Events describe observations; decoding them does not authenticate an observer.
mod model;
mod observations;
mod operations;

use std::collections::{BTreeMap, BTreeSet};

pub use model::*;
use observations::{HostState, ReadEvidence};
use operations::Operation;

pub fn evaluate_resume_json(input: &str) -> ResumeDecision {
    if input.len() > MAX_JSON_BYTES {
        return invalid_input();
    }
    match serde_json::from_str::<ResumeInput>(input) {
        Ok(input) => evaluate_resume(&input.plan, &input.approvals, &input.ledger),
        Err(_) => invalid_input(),
    }
}

pub fn evaluate_resume(plan: &Plan, approvals: &[Approval], ledger: &Ledger) -> ResumeDecision {
    if !bounded(plan, approvals, ledger) {
        return invalid_input();
    }
    let mut state = State::new(plan, approvals);
    let mut seen = BTreeMap::new();
    let mut last_at = 0;
    let mut accepted = Vec::new();
    for event in &ledger.events {
        if let Some(previous) = seen.get(&event.id) {
            if *previous != event {
                state.reject_event(event, ReasonCode::ConflictingEventId);
                break;
            }
            continue;
        }
        if event.seq != state.result.examined_revision + 1
            || event.at < last_at
            || event.at > ledger.as_of
        {
            state.reject_event(event, ReasonCode::InvalidLedgerOrder);
            break;
        }
        if event.actor != expected_actor(&event.record) {
            state.reject_event(event, ReasonCode::WrongEvidenceActor);
            break;
        }
        if let Err(code) = state.apply(event) {
            state.reject_event(event, code);
            break;
        }
        last_at = event.at;
        state.result.examined_revision = event.seq;
        state.result.evidence.push(event.id.clone());
        seen.insert(event.id.clone(), event);
        accepted.push(event);
    }
    match (ledger.confirmed_revision, &ledger.confirmation) {
        (None, _) | (_, None) => state.reject_checkpoint(ReasonCode::UnknownLedgerRevision),
        (Some(revision), _) if revision != state.result.examined_revision => {
            state.reject_checkpoint(ReasonCode::LedgerRevisionMismatch);
        }
        (_, Some(confirmation))
            if confirmation.plan != *plan || !confirmation.events.iter().eq(accepted) =>
        {
            state.reject_checkpoint(ReasonCode::LedgerContentMismatch);
        }
        (_, Some(_)) => {}
    }
    state.finish(ledger.as_of)
}

fn bounded(plan: &Plan, approvals: &[Approval], ledger: &Ledger) -> bool {
    if ledger.events.len() > MAX_EVENTS
        || ledger
            .confirmation
            .as_ref()
            .is_some_and(|confirmation| confirmation.events.len() > MAX_EVENTS)
        || [
            plan.aliases.len(),
            plan.operations.len(),
            plan.manifest_entries.len(),
            plan.independent_work.len(),
            plan.read_requires_staged.len(),
            approvals.len(),
        ]
        .into_iter()
        .any(|len| len > MAX_ENTRIES)
        || plan.manifest_entries.is_empty()
    {
        return false;
    }
    let unique = |ids: Vec<&Id>| ids.iter().copied().collect::<BTreeSet<_>>().len() == ids.len();
    unique(plan.aliases.iter().map(|alias| &alias.id).collect())
        && unique(plan.operations.iter().map(|item| &item.key).collect())
        && unique(
            plan.manifest_entries
                .iter()
                .map(|item| &item.item)
                .collect(),
        )
        && unique(plan.independent_work.iter().collect())
        && unique(plan.read_requires_staged.iter().collect())
        && plan.read_requires_staged.iter().all(|key| {
            plan.operations.iter().any(|item| {
                item.key == *key && item.run == plan.run && item.operation == OperationKind::Stage
            })
        })
        && plan
            .aliases
            .iter()
            .all(|alias| alias.target.end().is_some())
        && plan.human_step.as_ref().is_none_or(|step| {
            plan.operations.iter().any(|item| {
                item.key == step.operation
                    && item.run == plan.run
                    && matches!(
                        item.operation,
                        OperationKind::Detach | OperationKind::Restore
                    )
            })
        })
        && approvals.iter().all(|approval| {
            approval.targets.len() <= MAX_ENTRIES
                && approval.stops.len() <= MAX_ENTRIES
                && approval.operations.len() <= 5
                && approval.version != 0
        })
        && approvals.iter().enumerate().all(|(index, approval)| {
            approvals[index + 1..].iter().all(|other| {
                approval.id != other.id
                    || (approval.version.cmp(&other.version)
                        == approval.issued_at.cmp(&other.issued_at)
                        && approval.version != other.version)
            })
        })
}

fn empty_axis() -> Axis {
    Axis {
        state: ObservedState::Unconfirmed,
        evidence: None,
    }
}

fn empty_decision() -> ResumeDecision {
    ResumeDecision {
        decision: Decision::Hold,
        examined_revision: 0,
        saved_config: empty_axis(),
        live_attachment: empty_axis(),
        holder: empty_axis(),
        restore: ObservedState::Unconfirmed,
        read_state: ReadState::Incomplete,
        read_completed: Vec::new(),
        evidence: Vec::new(),
        findings: Vec::new(),
        operations: Vec::new(),
        proposals: Vec::new(),
        read_work: None,
        human_wait: None,
        independent_available: Vec::new(),
        independent_completed: Vec::new(),
        metrics: Metrics::default(),
    }
}

fn invalid_input() -> ResumeDecision {
    let mut result = empty_decision();
    result.findings.push(finding(
        ReasonCode::InvalidInput,
        None,
        Vec::new(),
        Observation::InputContract,
    ));
    result
}

fn finding(
    code: ReasonCode,
    operation: Option<Id>,
    evidence: Vec<Id>,
    need: Observation,
) -> Finding {
    let actor = match need {
        Observation::InputContract
        | Observation::LatestLedgerRevision
        | Observation::LedgerIntegrity
        | Observation::AppropriatePreparation => Actor::Ledger,
        Observation::CurrentApproval => Actor::ApprovalOwner,
        Observation::HolderIdentityAndGeneration | Observation::MatchingHolderRelease => {
            Actor::HolderObserver
        }
        Observation::FreshChallenge => Actor::GuestObserver,
        Observation::ManualOperationTerminal => Actor::Human,
        _ if code == ReasonCode::HumanActionPending => Actor::Human,
        _ => Actor::HostObserver,
    };
    Finding {
        code,
        operation,
        evidence,
        required_observation: Some(need),
        responsible_actor: Some(actor),
        approval: None,
    }
}

fn expected_actor(record: &EventKind) -> Actor {
    match record {
        EventKind::Prepared { .. }
        | EventKind::Reserved { .. }
        | EventKind::HumanWait { .. }
        | EventKind::HumanNotice { .. } => Actor::Ledger,
        EventKind::Receipt { .. }
        | EventKind::Terminal { .. }
        | EventKind::RequestUnavailable { .. }
        | EventKind::Live { .. }
        | EventKind::Saved { .. }
        | EventKind::Route { .. }
        | EventKind::Staged { .. }
        | EventKind::HostArtifact { .. } => Actor::HostObserver,
        EventKind::GuestReply { .. }
        | EventKind::ReadSummary { .. }
        | EventKind::ChallengeIssued { .. } => Actor::GuestObserver,
        EventKind::Holder { .. }
        | EventKind::HolderLost { .. }
        | EventKind::Released { .. }
        | EventKind::NoHolder { .. } => Actor::HolderObserver,
        EventKind::ApprovalStopped { .. } => Actor::ApprovalOwner,
        EventKind::HumanResponded { .. } => Actor::Human,
        EventKind::IndependentCompleted { .. } => Actor::IndependentWorker,
    }
}

struct State<'a> {
    plan: &'a Plan,
    approvals: &'a [Approval],
    result: ResumeDecision,
    integrity_hold: bool,
    aliases: BTreeMap<&'a Id, &'a Target>,
    operations: BTreeMap<&'a Id, Operation<'a>>,
    stops: BTreeMap<(Id, Id), Id>,
    host: HostState,
    reads: ReadEvidence,
    wait_open: bool,
    wait_notice: bool,
    wait_response: bool,
    human_terminal: bool,
    last_human_change: u64,
    completed: BTreeSet<Id>,
}

impl<'a> State<'a> {
    fn new(plan: &'a Plan, approvals: &'a [Approval]) -> Self {
        Self {
            plan,
            approvals,
            result: empty_decision(),
            integrity_hold: false,
            aliases: plan
                .aliases
                .iter()
                .map(|alias| (&alias.id, &alias.target))
                .collect(),
            operations: BTreeMap::new(),
            stops: BTreeMap::new(),
            host: HostState::default(),
            reads: ReadEvidence::default(),
            wait_open: false,
            wait_notice: false,
            wait_response: false,
            human_terminal: false,
            last_human_change: 0,
            completed: BTreeSet::new(),
        }
    }

    fn target(&self, alias: &Id) -> Result<&'a Target, ReasonCode> {
        self.aliases
            .get(alias)
            .copied()
            .ok_or(ReasonCode::ScopeUnknown)
    }

    fn reject_event(&mut self, event: &Event, code: ReasonCode) {
        self.integrity_hold = true;
        let mut evidence = vec![event.id.clone()];
        if code == ReasonCode::ConflictingTerminalEvidence {
            let key = match &event.record {
                EventKind::Terminal { key, .. }
                | EventKind::Receipt { key, .. }
                | EventKind::Staged { key, .. } => Some(key),
                _ => None,
            };
            if let Some(operation) = key.and_then(|key| self.operations.get(key)) {
                evidence.extend(operation.terminal.iter().map(|(id, _)| id.clone()));
                evidence.extend(operation.receipts.values().cloned());
                evidence.extend(operation.stage_observed.iter().map(|(_, id)| id.clone()));
            }
        }
        let need = match code {
            ReasonCode::ScopeUnknown | ReasonCode::ScopeMismatch => Observation::CanonicalTarget,
            ReasonCode::ApprovalMissing
            | ReasonCode::ApprovalExpired
            | ReasonCode::ApprovalRevoked
            | ReasonCode::ApprovalStopped
            | ReasonCode::ApprovalLimit
            | ReasonCode::ApprovalVersionMismatch
            | ReasonCode::ApprovalScopeUnsupported => Observation::CurrentApproval,
            ReasonCode::HumanOutcomeUnconfirmed => Observation::ManualOperationTerminal,
            ReasonCode::LiveUnconfirmed => Observation::LiveAttachmentAfterLastChange,
            ReasonCode::ReleaseUnconfirmed => Observation::MatchingHolderRelease,
            ReasonCode::PendingRequest => Observation::ExistingRequestTerminalAndIssuerQuiesced,
            _ => Observation::LedgerIntegrity,
        };
        let mut finding = finding(code, None, evidence, need);
        if let EventKind::Reserved { attempt, .. } = &event.record
            && let Some(item) = self
                .plan
                .operations
                .iter()
                .find(|item| item.key == attempt.key)
        {
            finding.operation = Some(item.key.clone());
            finding = self.with_approval(finding, item, event.at);
        }
        self.result.findings.push(finding);
    }

    fn reject_checkpoint(&mut self, code: ReasonCode) {
        self.integrity_hold = true;
        let evidence = self.result.evidence.last().cloned().into_iter().collect();
        self.result.findings.push(finding(
            code,
            None,
            evidence,
            Observation::LatestLedgerRevision,
        ));
    }

    fn apply(&mut self, event: &Event) -> Result<(), ReasonCode> {
        match &event.record {
            EventKind::Prepared { .. }
            | EventKind::Reserved { .. }
            | EventKind::Receipt { .. }
            | EventKind::Terminal { .. }
            | EventKind::RequestUnavailable { .. }
            | EventKind::ApprovalStopped { .. }
            | EventKind::Staged { .. } => self.apply_operation(event),
            EventKind::HumanWait { step }
            | EventKind::HumanNotice { step, .. }
            | EventKind::HumanResponded { step, .. } => self.apply_human(event, step),
            EventKind::IndependentCompleted { work } => {
                if !self.plan.independent_work.contains(work) {
                    return Err(ReasonCode::InvalidInput);
                }
                if self.completed.insert(work.clone())
                    && self.wait_open
                    && !self.recovery_confirmed()
                {
                    self.result
                        .metrics
                        .independent_completed_while_waiting
                        .push(work.clone());
                }
                Ok(())
            }
            _ => self.apply_observation(event),
        }
    }

    fn apply_human(&mut self, event: &Event, step: &Id) -> Result<(), ReasonCode> {
        if !self
            .plan
            .human_step
            .as_ref()
            .is_some_and(|planned| &planned.id == step)
        {
            return Err(ReasonCode::InvalidInput);
        }
        if matches!(
            event.record,
            EventKind::HumanNotice { .. } | EventKind::HumanResponded { .. }
        ) && !self.wait_notice
            && !self.wait_response
        {
            let action = self
                .plan
                .human_step
                .as_ref()
                .ok_or(ReasonCode::InvalidInput)?;
            let item = self
                .plan
                .operations
                .iter()
                .find(|item| item.key == action.operation)
                .ok_or(ReasonCode::UnknownOperation)?;
            let target = self.target(&item.target)?;
            if target != self.target(&self.plan.target)? {
                return Err(ReasonCode::ScopeMismatch);
            }
            self.manual_dispatch_ready(action, item, target, event.at)?;
        }
        match &event.record {
            EventKind::HumanWait { .. } => {
                self.wait_open = true;
            }
            EventKind::HumanNotice { renotification, .. } if self.wait_open => {
                self.wait_notice = true;
                if !self.human_terminal {
                    self.last_human_change = event.seq;
                }
                if *renotification {
                    self.result.metrics.renotifications += 1;
                } else {
                    self.result.metrics.questions += 1;
                }
            }
            EventKind::HumanResponded {
                operation_terminal, ..
            } if self.wait_open => {
                if self.human_terminal && !operation_terminal {
                    return Err(ReasonCode::InvalidLedgerOrder);
                }
                self.wait_response = true;
                if !self.human_terminal {
                    self.last_human_change = event.seq;
                }
                self.human_terminal = *operation_terminal;
                self.result.metrics.owner_responses += 1;
            }
            _ => return Err(ReasonCode::InvalidLedgerOrder),
        }
        Ok(())
    }

    fn human_in_flight(&self) -> bool {
        (self.wait_notice || self.wait_response) && !self.human_terminal
    }

    fn finish(mut self, as_of: u64) -> ResumeDecision {
        self.result.independent_available = self
            .plan
            .independent_work
            .iter()
            .filter(|id| !self.completed.contains(*id))
            .cloned()
            .collect();
        self.result.independent_completed = self.completed.iter().cloned().collect();
        self.set_observation_results();
        self.set_operation_results();
        let Ok(target) = self.target(&self.plan.target) else {
            self.result.findings.push(finding(
                ReasonCode::ScopeUnknown,
                None,
                Vec::new(),
                Observation::CanonicalTarget,
            ));
            return self.result;
        };
        let pending_findings: Vec<_> = self
            .pending(target)
            .iter()
            .map(|operation| {
                let unavailable = operation.unavailable.as_ref();
                let code = if unavailable.is_some() {
                    ReasonCode::RequestUnavailable
                } else {
                    ReasonCode::PendingRequest
                };
                let evidence = operation
                    .reserved
                    .iter()
                    .map(|(_, id, _)| id.clone())
                    .chain(unavailable.cloned())
                    .chain(operation.terminal.iter().map(|(id, _)| id.clone()))
                    .collect();
                finding(
                    code,
                    Some(operation.item.key.clone()),
                    evidence,
                    Observation::ExistingRequestTerminalAndIssuerQuiesced,
                )
            })
            .collect();
        let any_pending = !pending_findings.is_empty();
        let unresolved_location = pending_findings
            .iter()
            .any(|reason| reason.code == ReasonCode::RequestUnavailable);
        self.result.findings.extend(pending_findings);
        if self.integrity_hold {
            return self.result;
        }
        if any_pending {
            self.result.decision = if unresolved_location {
                Decision::Hold
            } else {
                Decision::Track
            };
            return self.result;
        }
        if self.recovery_confirmed()
            || (!self.plan.restore_required && self.result.read_state == ReadState::ReadDone)
        {
            self.result.decision = Decision::Closed;
            return self.result;
        }

        if self.human_in_flight() {
            self.propose_human(as_of, target);
            self.result.metrics.pending_human_steps = usize::from(self.result.human_wait.is_some());
            return self.result;
        }
        self.propose_prepared(as_of, target);
        self.propose_reads(as_of, target);
        self.propose_human(as_of, target);
        self.result.metrics.pending_human_steps = usize::from(self.result.human_wait.is_some());
        self.result.decision = if self
            .result
            .human_wait
            .as_ref()
            .is_some_and(|wait| wait.question_needed || self.wait_notice || self.wait_response)
        {
            Decision::WaitForHuman
        } else if !self.result.proposals.is_empty() || self.result.read_work.is_some() {
            Decision::Progress
        } else {
            Decision::Hold
        };
        self.result
    }
}

#[cfg(test)]
mod fixtures;
