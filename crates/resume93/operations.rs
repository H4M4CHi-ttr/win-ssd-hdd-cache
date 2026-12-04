use super::*;

pub(super) struct Operation<'a> {
    pub(super) item: &'a PlanItem,
    pub(super) target: &'a Target,
    pub(super) operation_id: Id,
    pub(super) prepared: Id,
    pub(super) reserved: Option<(u64, Id, u32)>,
    pub(super) receipts: BTreeMap<(Id, bool), Id>,
    pub(super) terminal: Option<(Id, TerminalOutcome)>,
    pub(super) quiesced: bool,
    pub(super) terminal_seq: u64,
    pub(super) stage_observed: Option<(u64, Id)>,
    pub(super) unavailable: Option<Id>,
}

impl<'a> Operation<'a> {
    fn pending(&self) -> bool {
        self.reserved.is_some() && !self.quiesced
    }

    fn same_slot(&self, other: &Self) -> bool {
        self.item.key == other.item.key
            || (self.item.approval == other.item.approval
                && self.item.operation == other.item.operation
                && self.target == other.target
                && self.item.arguments == other.item.arguments)
    }
}

impl<'a> State<'a> {
    pub(super) fn apply_operation(&mut self, event: &Event) -> Result<(), ReasonCode> {
        match &event.record {
            EventKind::Prepared { attempt } => {
                let (item, target) = self.validate_attempt(attempt)?;
                if let Some(existing) = self.operations.get(&item.key) {
                    return if existing.operation_id == attempt.operation_id {
                        Ok(())
                    } else {
                        Err(ReasonCode::OperationConflict)
                    };
                }
                if self
                    .operations
                    .values()
                    .any(|op| op.operation_id == attempt.operation_id)
                    || item.operation == OperationKind::Read
                {
                    return Err(ReasonCode::OperationConflict);
                }
                self.operations.insert(
                    &item.key,
                    Operation {
                        item,
                        target,
                        operation_id: attempt.operation_id.clone(),
                        prepared: event.id.clone(),
                        reserved: None,
                        receipts: BTreeMap::new(),
                        terminal: None,
                        quiesced: false,
                        terminal_seq: 0,
                        stage_observed: None,
                        unavailable: None,
                    },
                );
            }
            EventKind::Reserved {
                attempt,
                approval_version,
                expected_revision,
            } => {
                self.reserve(event, attempt, *approval_version, *expected_revision)?;
            }
            EventKind::Receipt {
                key,
                operation_id,
                request,
                completion,
            } => {
                let operation = self.issued(key, operation_id)?;
                if operation
                    .receipts
                    .keys()
                    .any(|(previous, _)| previous != request)
                {
                    return Err(ReasonCode::ConflictingTerminalEvidence);
                }
                if !completion && operation.receipts.contains_key(&(request.clone(), true)) {
                    return Err(ReasonCode::ConflictingTerminalEvidence);
                }
                operation
                    .receipts
                    .entry((request.clone(), *completion))
                    .or_insert_with(|| event.id.clone());
                operation.unavailable = None;
            }
            EventKind::RequestUnavailable { key, operation_id } => {
                let operation = self.issued(key, operation_id)?;
                if operation.pending() {
                    operation.unavailable = Some(event.id.clone());
                }
            }
            EventKind::Terminal {
                key,
                operation_id,
                outcome,
                issuer_quiesced,
            } => {
                let operation = self.issued(key, operation_id)?;
                if operation
                    .terminal
                    .as_ref()
                    .is_some_and(|(_, previous)| previous != outcome)
                    || (operation.quiesced && !issuer_quiesced)
                    || (*outcome == TerminalOutcome::NeverWillRun
                        && operation.stage_observed.is_some())
                {
                    return Err(ReasonCode::ConflictingTerminalEvidence);
                }
                if !operation.quiesced {
                    operation.terminal = Some((event.id.clone(), *outcome));
                    operation.terminal_seq = event.seq;
                    operation.quiesced = *issuer_quiesced;
                    operation.unavailable = None;
                }
            }
            EventKind::Staged {
                key,
                operation_id,
                arguments,
            } => {
                let operation = self.issued(key, operation_id)?;
                if operation.item.operation != OperationKind::Stage
                    || &operation.item.arguments != arguments
                    || operation
                        .terminal
                        .as_ref()
                        .is_some_and(|(_, result)| *result == TerminalOutcome::NeverWillRun)
                {
                    return Err(ReasonCode::ConflictingTerminalEvidence);
                }
                operation.stage_observed = Some((event.seq, event.id.clone()));
            }
            EventKind::ApprovalStopped { approval, stop } => {
                if !self
                    .approvals
                    .iter()
                    .any(|entry| &entry.id == approval && entry.stops.contains(stop))
                {
                    return Err(ReasonCode::ApprovalMissing);
                }
                self.stops
                    .entry((approval.clone(), stop.clone()))
                    .or_insert_with(|| event.id.clone());
            }
            _ => unreachable!("operation records only"),
        }
        Ok(())
    }

    fn validate_attempt(
        &self,
        attempt: &Attempt,
    ) -> Result<(&'a PlanItem, &'a Target), ReasonCode> {
        let item = self
            .plan
            .operations
            .iter()
            .find(|item| item.key == attempt.key)
            .ok_or(ReasonCode::UnknownOperation)?;
        let target = self.target(&item.target)?;
        if target != self.target(&attempt.target)?
            || (item.run == self.plan.run && target != self.target(&self.plan.target)?)
        {
            return Err(ReasonCode::ScopeMismatch);
        }
        if item.run != attempt.run || item.arguments != attempt.arguments {
            return Err(ReasonCode::OperationConflict);
        }
        Ok((item, target))
    }

    fn reserve(
        &mut self,
        event: &Event,
        attempt: &Attempt,
        version: u32,
        expected_revision: u64,
    ) -> Result<(), ReasonCode> {
        let (item, target) = self.validate_attempt(attempt)?;
        if self
            .plan
            .human_step
            .as_ref()
            .is_some_and(|step| step.operation == item.key)
        {
            return Err(ReasonCode::OperationConflict);
        }
        if expected_revision != self.result.examined_revision {
            return Err(ReasonCode::InvalidLedgerOrder);
        }
        let operation = self
            .operations
            .get(&item.key)
            .ok_or(ReasonCode::UnknownOperation)?;
        if operation.operation_id != attempt.operation_id {
            return Err(ReasonCode::OperationConflict);
        }
        if self
            .operations
            .values()
            .any(|other| other.reserved.is_some() && operation.same_slot(other))
        {
            self.result.metrics.repeated_reservations += 1;
            return Err(ReasonCode::OperationConflict);
        }
        if !self.pending(target).is_empty() {
            return Err(ReasonCode::PendingRequest);
        }
        let approval = self.approval(item, target, event.at)?;
        if approval.version != version {
            return Err(ReasonCode::ApprovalVersionMismatch);
        }
        if target == self.target(&self.plan.target)? {
            self.operation_precondition(item, target)?;
        } else if matches!(
            item.operation,
            OperationKind::Detach | OperationKind::Restore
        ) {
            // This ledger provides detailed host observations for the selected trial's target.
            return Err(ReasonCode::ReleaseUnconfirmed);
        }
        let operation = self
            .operations
            .get_mut(&item.key)
            .ok_or(ReasonCode::UnknownOperation)?;
        operation.reserved = Some((event.seq, event.id.clone(), version));
        self.result.metrics.reservation_events += 1;
        Ok(())
    }

    fn issued(&mut self, key: &Id, operation_id: &Id) -> Result<&mut Operation<'a>, ReasonCode> {
        let operation = self
            .operations
            .get_mut(key)
            .ok_or(ReasonCode::UnknownOperation)?;
        if operation.reserved.is_none() || &operation.operation_id != operation_id {
            return Err(ReasonCode::OperationConflict);
        }
        Ok(operation)
    }

    pub(super) fn pending(&self, target: &Target) -> Vec<&Operation<'a>> {
        self.operations
            .values()
            .filter(|op| op.pending() && target.overlaps(op.target))
            .collect()
    }

    pub(super) fn last_change(&self, target: &Target) -> u64 {
        self.operations
            .values()
            .filter(|op| target.overlaps(op.target))
            .map(|op| {
                op.terminal_seq
                    .max(op.reserved.as_ref().map_or(0, |(seq, _, _)| *seq))
            })
            .max()
            .unwrap_or(0)
    }

    pub(super) fn last_attach_reservation(&self, target: &Target) -> u64 {
        self.operations
            .values()
            .filter(|op| target.overlaps(op.target) && op.item.operation == OperationKind::Attach)
            .filter_map(|op| op.reserved.as_ref().map(|(seq, _, _)| *seq))
            .max()
            .unwrap_or(0)
    }

    pub(super) fn last_acquire(&self, target: &Target) -> u64 {
        self.operations
            .values()
            .filter(|op| {
                target.overlaps(op.target)
                    && matches!(
                        op.item.operation,
                        OperationKind::Attach | OperationKind::Stage
                    )
            })
            .map(|op| {
                op.terminal_seq
                    .max(op.reserved.as_ref().map_or(0, |(seq, _, _)| *seq))
            })
            .max()
            .unwrap_or(0)
    }

    pub(super) fn required_for_operation(code: ReasonCode) -> Observation {
        match code {
            ReasonCode::ScopeUnknown | ReasonCode::ScopeMismatch => Observation::CanonicalTarget,
            ReasonCode::HolderUnconfirmed => Observation::HolderIdentityAndGeneration,
            ReasonCode::ReleaseUnconfirmed => Observation::MatchingHolderRelease,
            ReasonCode::LiveUnconfirmed => Observation::LiveAttachmentAfterLastChange,
            ReasonCode::SavedUnconfirmed => Observation::SavedBaselineAfterLastChange,
            ReasonCode::StageUnconfirmed => Observation::IndependentStageVerification,
            ReasonCode::TrialWorkStopped => Observation::IndependentArtifactVerification,
            ReasonCode::HumanOutcomeUnconfirmed => Observation::ManualOperationTerminal,
            _ => Observation::CurrentApproval,
        }
    }

    fn operation_precondition(&self, item: &PlanItem, target: &Target) -> Result<(), ReasonCode> {
        if self.human_in_flight() {
            return Err(ReasonCode::HumanOutcomeUnconfirmed);
        }
        match item.operation {
            OperationKind::Attach | OperationKind::Stage
                if item.run == self.plan.run && self.new_trial_work_stopped() =>
            {
                Err(ReasonCode::TrialWorkStopped)
            }
            OperationKind::Attach | OperationKind::Stage if self.host.live_unavailable() => {
                Err(ReasonCode::LiveUnconfirmed)
            }
            OperationKind::Attach | OperationKind::Stage if self.host.holder_disrupted() => {
                Err(ReasonCode::HolderUnconfirmed)
            }
            OperationKind::Attach if self.host.holder_held() => Err(ReasonCode::HolderUnconfirmed),
            OperationKind::Attach if self.host.live_value() == Some(true) => {
                Err(ReasonCode::LiveUnconfirmed)
            }
            OperationKind::Detach | OperationKind::Restore => {
                if !self.host.release_after(self.last_acquire(target), false) {
                    return Err(ReasonCode::ReleaseUnconfirmed);
                }
                let boundary = self.last_change(target).max(self.last_human_change);
                let live = self.host.live_after(boundary);
                let required = item.operation == OperationKind::Detach;
                if live != Some(required) {
                    return Err(ReasonCode::LiveUnconfirmed);
                }
                if item.operation == OperationKind::Restore {
                    let saved = self.host.saved_after(boundary);
                    if saved == Some(&self.plan.baseline)
                        || (self.last_human_change > 0 && saved.is_none())
                    {
                        return Err(ReasonCode::SavedUnconfirmed);
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn current_approval(&self, item: &PlanItem, time: u64) -> Option<&'a Approval> {
        self.approvals
            .iter()
            .filter(|approval| approval.id == item.approval && approval.issued_at <= time)
            .max_by_key(|approval| approval.version)
    }

    pub(super) fn with_approval(
        &self,
        mut finding: Finding,
        item: &PlanItem,
        time: u64,
    ) -> Finding {
        if finding.required_observation != Some(Observation::CurrentApproval)
            && finding.code != ReasonCode::ScopeMismatch
        {
            return finding;
        }
        if let Some(approval) = self.current_approval(item, time) {
            finding.approval = Some(ApprovalEvidence {
                id: approval.id.clone(),
                version: approval.version,
                statement: approval.statement.clone(),
                statement_digest: approval.statement_digest.clone(),
                expires_at: approval.expires_at,
                revoked_at: approval.revoked_at,
            });
            if finding.code == ReasonCode::ApprovalStopped {
                finding
                    .evidence
                    .extend(approval.stops.iter().filter_map(|stop| {
                        self.stops
                            .get(&(approval.id.clone(), stop.clone()))
                            .cloned()
                    }));
            }
        }
        finding
    }

    pub(super) fn approval(
        &self,
        item: &PlanItem,
        target: &Target,
        time: u64,
    ) -> Result<&'a Approval, ReasonCode> {
        let approval = self
            .current_approval(item, time)
            .ok_or(ReasonCode::ApprovalMissing)?;
        let binds_single_read_or_human_item = self.plan.operations.iter().any(|entry| {
            entry.approval == approval.id
                && (entry.operation == OperationKind::Read
                    || self
                        .plan
                        .human_step
                        .as_ref()
                        .is_some_and(|step| step.operation == entry.key))
        });
        if (approval.operations.contains(&OperationKind::Read) && approval.operations.len() != 1)
            || (binds_single_read_or_human_item
                && self
                    .plan
                    .operations
                    .iter()
                    .filter(|entry| entry.approval == approval.id)
                    .count()
                    != 1)
        {
            return Err(ReasonCode::ApprovalScopeUnsupported);
        }
        if approval.owner != self.plan.approval_owner
            || !approval
                .targets
                .iter()
                .any(|alias| self.target(alias) == Ok(target))
            || !approval.operations.contains(&item.operation)
        {
            return Err(ReasonCode::ScopeMismatch);
        }
        if approval.revoked_at.is_some_and(|at| time >= at) {
            return Err(ReasonCode::ApprovalRevoked);
        }
        if approval.expires_at.is_some_and(|at| time >= at) {
            return Err(ReasonCode::ApprovalExpired);
        }
        if approval.stops.iter().any(|stop| {
            self.stops
                .contains_key(&(approval.id.clone(), stop.clone()))
        }) {
            return Err(ReasonCode::ApprovalStopped);
        }
        let (uses, bytes) = self
            .operations
            .values()
            .filter(|op| op.reserved.is_some() && op.item.approval == approval.id)
            .fold((1, u128::from(item.bytes)), |(uses, bytes), op| {
                (uses + 1, bytes + u128::from(op.item.bytes))
            });
        if uses > approval.max_uses || bytes > u128::from(approval.max_bytes) {
            return Err(ReasonCode::ApprovalLimit);
        }
        Ok(approval)
    }

    pub(super) fn propose_prepared(&mut self, as_of: u64, target: &Target) {
        for operation in self.operations.values().filter(|operation| {
            operation.target == target
                && operation.item.run == self.plan.run
                && operation.reserved.is_none()
                && self
                    .plan
                    .human_step
                    .as_ref()
                    .is_none_or(|step| step.operation != operation.item.key)
        }) {
            let competing = self
                .operations
                .values()
                .find(|other| other.reserved.is_some() && operation.same_slot(other));
            if let Some(competing) = competing {
                let evidence = competing
                    .reserved
                    .iter()
                    .map(|(_, id, _)| id.clone())
                    .collect();
                self.result.findings.push(finding(
                    ReasonCode::OperationConflict,
                    Some(operation.item.key.clone()),
                    evidence,
                    Observation::LedgerIntegrity,
                ));
                continue;
            }
            let required = self
                .operation_precondition(operation.item, target)
                .and_then(|()| self.approval(operation.item, target, as_of));
            match required {
                Ok(approval) => self.result.proposals.push(ProposedOperation {
                    expected_log_revision: self.result.examined_revision,
                    item: operation.item.clone(),
                    canonical_target: target.clone(),
                    approval_version: approval.version,
                    operation_id: operation.operation_id.clone(),
                }),
                Err(code) => {
                    let blocked = finding(
                        code,
                        Some(operation.item.key.clone()),
                        std::iter::once(operation.prepared.clone())
                            .chain(self.host.evidence_ids())
                            .collect(),
                        Self::required_for_operation(code),
                    );
                    self.result
                        .findings
                        .push(self.with_approval(blocked, operation.item, as_of));
                }
            }
        }
    }

    pub(super) fn set_operation_results(&mut self) {
        self.result.metrics.unresolved_reservations =
            self.operations.values().filter(|op| op.pending()).count();
        self.result.operations = self
            .operations
            .values()
            .map(|op| {
                let reserve_seq = op.reserved.as_ref().map_or(u64::MAX, |(seq, _, _)| *seq);
                let selected = self.target(&self.plan.target) == Ok(op.target)
                    && self.last_change(op.target) == op.terminal_seq.max(reserve_seq)
                    && op
                        .terminal
                        .as_ref()
                        .is_none_or(|(_, result)| *result == TerminalOutcome::Succeeded);
                let postcondition = match op.item.operation {
                    OperationKind::Attach if selected && self.host.live_value() == Some(true) => {
                        self.host.live_evidence_after(reserve_seq)
                    }
                    OperationKind::Detach if selected && self.host.live_value() == Some(false) => {
                        self.host.live_evidence_after(reserve_seq)
                    }
                    OperationKind::Restore
                        if selected
                            && self.host.saved_after(reserve_seq) == Some(&self.plan.baseline) =>
                    {
                        self.host.saved_evidence_after(reserve_seq)
                    }
                    OperationKind::Stage => op
                        .stage_observed
                        .as_ref()
                        .filter(|(seq, _)| *seq > reserve_seq)
                        .map(|(_, id)| id.clone()),
                    _ => None,
                };
                OperationState {
                    item: op.item.clone(),
                    operation_id: op.operation_id.clone(),
                    prepared: op.prepared.clone(),
                    reserved: op.reserved.as_ref().map(|(_, id, _)| id.clone()),
                    receipts: op
                        .receipts
                        .iter()
                        .map(|((request, completion), evidence)| RequestReceipt {
                            request: request.clone(),
                            completion: *completion,
                            evidence: evidence.clone(),
                        })
                        .collect(),
                    terminal: op.terminal.as_ref().map(|(id, _)| id.clone()),
                    issuer_quiesced: op.quiesced,
                    outcome: op.terminal.as_ref().map(|(_, result)| *result),
                    postcondition,
                }
            })
            .collect();
    }
}
