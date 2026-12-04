use super::*;

struct Observed<T> {
    seq: u64,
    id: Id,
    value: Option<T>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HolderState {
    Held,
    Lost,
    Released,
    NoneObserved,
}

struct Holder {
    seq: u64,
    acquired_seq: u64,
    id: Id,
    instance: Option<Id>,
    generation: u64,
    state: HolderState,
}

#[derive(Default)]
pub(super) struct HostState {
    live: Option<Observed<bool>>,
    saved: Option<Observed<Id>>,
    holder: Option<Holder>,
    route: Option<(u64, Id, Binding)>,
    route_generation: u64,
    invalid_route: Option<Id>,
}

impl HostState {
    pub(super) fn live_unavailable(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|observation| observation.value.is_none())
    }

    pub(super) fn has_released_holder(&self) -> bool {
        self.holder
            .as_ref()
            .is_some_and(|holder| holder.state == HolderState::Released)
    }

    pub(super) fn live_value(&self) -> Option<bool> {
        self.live.as_ref()?.value
    }

    pub(super) fn live_after(&self, seq: u64) -> Option<bool> {
        self.live
            .as_ref()
            .filter(|observation| observation.seq > seq)?
            .value
    }

    pub(super) fn saved_after(&self, seq: u64) -> Option<&Id> {
        self.saved
            .as_ref()
            .filter(|observation| observation.seq > seq)?
            .value
            .as_ref()
    }

    pub(super) fn live_evidence_after(&self, seq: u64) -> Option<Id> {
        self.live
            .as_ref()
            .filter(|observation| observation.seq > seq)
            .map(|observation| observation.id.clone())
    }

    pub(super) fn saved_evidence_after(&self, seq: u64) -> Option<Id> {
        self.saved
            .as_ref()
            .filter(|observation| observation.seq > seq)
            .map(|observation| observation.id.clone())
    }

    pub(super) fn holder_held(&self) -> bool {
        self.holder
            .as_ref()
            .is_some_and(|holder| holder.state == HolderState::Held)
    }

    pub(super) fn holder_disrupted(&self) -> bool {
        self.holder
            .as_ref()
            .is_some_and(|holder| holder.state == HolderState::Lost)
    }

    pub(super) fn release_after(&self, seq: u64, accept_no_holder: bool) -> bool {
        self.holder.as_ref().is_some_and(|holder| {
            holder.seq > seq
                && (holder.state == HolderState::Released
                    || (accept_no_holder && holder.state == HolderState::NoneObserved))
        })
    }

    fn recovery_boundary(&self, last_change: u64) -> u64 {
        last_change.max(self.holder.as_ref().map_or(0, |holder| holder.seq))
    }

    pub(super) fn evidence_ids(&self) -> impl Iterator<Item = Id> + '_ {
        self.live
            .iter()
            .map(|observation| observation.id.clone())
            .chain(self.saved.iter().map(|observation| observation.id.clone()))
            .chain(self.holder.iter().map(|holder| holder.id.clone()))
            .chain(self.invalid_route.iter().cloned())
            .chain(self.route.iter().map(|(_, id, _)| id.clone()))
    }
}

#[derive(Default)]
struct ItemEvidence {
    guest: Option<(Id, ManifestEntry)>,
    artifact: Option<(Id, ManifestEntry)>,
}

#[derive(Default)]
pub(super) struct ReadEvidence {
    active: Option<(u64, Id, Challenge)>,
    issued: BTreeMap<u64, (Id, Challenge)>,
    observed_nonces: BTreeSet<Id>,
    last_generation: u64,
    seen: BTreeMap<(u64, Id), ItemEvidence>,
    complete: BTreeSet<Id>,
    failed: bool,
}

impl<'a> State<'a> {
    fn selected(&self, alias: &Id) -> Result<bool, ReasonCode> {
        Ok(self.target(alias)? == self.target(&self.plan.target)?)
    }

    fn same_binding(&self, left: &Binding, right: &Binding) -> bool {
        self.target(&left.target)
            .is_ok_and(|target| self.target(&right.target) == Ok(target))
            && left.run == right.run
            && left.boot == right.boot
            && left.session == right.session
            && left.route == right.route
            && left.route_generation == right.route_generation
            && left.holder_generation == right.holder_generation
            && left.manifest == right.manifest
            && left.source == right.source
    }

    fn matches_plan(&self, binding: &Binding) -> bool {
        self.selected(&binding.target) == Ok(true)
            && binding.run == self.plan.run
            && binding.source == self.plan.guest_source
            && binding.manifest == self.plan.manifest
    }

    fn note(&mut self, code: ReasonCode, event: &Event, need: Observation) {
        self.result
            .findings
            .push(finding(code, None, vec![event.id.clone()], need));
    }

    pub(super) fn apply_observation(&mut self, event: &Event) -> Result<(), ReasonCode> {
        match &event.record {
            EventKind::Live { target, attached } if self.selected(target)? => {
                if *attached != Some(true) || self.host.live_value() != Some(true) {
                    self.host.route = None;
                    self.reads.active = None;
                }
                self.host.live = Some(Observed {
                    seq: event.seq,
                    id: event.id.clone(),
                    value: *attached,
                });
            }
            EventKind::Saved { target, baseline } if self.selected(target)? => {
                self.host.saved = Some(Observed {
                    seq: event.seq,
                    id: event.id.clone(),
                    value: baseline.clone(),
                });
            }
            EventKind::Holder {
                target,
                instance,
                generation,
            } if self.selected(target)? => {
                if let Some(current) = &self.host.holder {
                    if current.state == HolderState::Held
                        && current.instance.as_ref() == Some(instance)
                        && current.generation == *generation
                    {
                        return Ok(());
                    }
                    if *generation <= current.generation {
                        self.note(
                            ReasonCode::HolderUnconfirmed,
                            event,
                            Observation::HolderIdentityAndGeneration,
                        );
                        return Ok(());
                    }
                    if !matches!(
                        current.state,
                        HolderState::Released | HolderState::NoneObserved
                    ) {
                        return Err(ReasonCode::InvalidLedgerOrder);
                    }
                }
                if *generation == 0 {
                    return Err(ReasonCode::InvalidLedgerOrder);
                }
                self.host.holder = Some(Holder {
                    seq: event.seq,
                    acquired_seq: event.seq,
                    id: event.id.clone(),
                    instance: Some(instance.clone()),
                    generation: *generation,
                    state: HolderState::Held,
                });
                self.host.route = None;
                self.reads.active = None;
            }
            EventKind::HolderLost {
                target,
                instance,
                generation,
            } if self.selected(target)? => {
                self.note(
                    ReasonCode::HolderUnconfirmed,
                    event,
                    Observation::HolderIdentityAndGeneration,
                );
                if self.host.holder.as_ref().is_none_or(|holder| {
                    holder.state != HolderState::Released || *generation > holder.generation
                }) {
                    self.lose_holder(event);
                    if let Some(holder) = &self.host.holder
                        && holder.generation != 0
                        && (*generation != holder.generation
                            || holder.instance.as_ref() != Some(instance))
                    {
                        return Err(ReasonCode::InvalidLedgerOrder);
                    }
                }
            }
            EventKind::NoHolder { target } if self.selected(target)? => {
                if self.host.holder.is_none()
                    || self
                        .host
                        .holder
                        .as_ref()
                        .is_some_and(|holder| holder.state == HolderState::NoneObserved)
                {
                    self.host.holder = Some(Holder {
                        seq: event.seq,
                        acquired_seq: 0,
                        id: event.id.clone(),
                        instance: None,
                        generation: 0,
                        state: HolderState::NoneObserved,
                    });
                } else {
                    self.note(
                        ReasonCode::ReleaseUnconfirmed,
                        event,
                        Observation::MatchingHolderRelease,
                    );
                }
            }
            EventKind::Released {
                target,
                instance,
                generation,
                requests_drained,
            } if self.selected(target)? => {
                let target = self.target(target)?;
                if self.host.holder.as_ref().is_some_and(|holder| {
                    holder.state == HolderState::Released
                        && holder.generation == *generation
                        && holder.instance.as_ref() == Some(instance)
                        && *requests_drained
                }) {
                    return Ok(());
                }
                if let Some(holder) = self.host.holder.as_ref().filter(|holder| {
                    holder.instance.as_ref() == Some(instance)
                        && holder.generation == *generation
                        && holder.acquired_seq > self.last_attach_reservation(target)
                        && *requests_drained
                        && self.pending(target).is_empty()
                }) {
                    self.host.holder = Some(Holder {
                        seq: event.seq,
                        acquired_seq: holder.acquired_seq,
                        id: event.id.clone(),
                        instance: holder.instance.clone(),
                        generation: *generation,
                        state: HolderState::Released,
                    });
                    self.host.route = None;
                    self.reads.active = None;
                } else {
                    self.note(
                        ReasonCode::ReleaseUnconfirmed,
                        event,
                        Observation::MatchingHolderRelease,
                    );
                }
            }
            EventKind::Route { binding } if binding.run == self.plan.run => {
                self.apply_route(event, binding);
            }
            EventKind::ChallengeIssued { challenge } if challenge.binding.run == self.plan.run => {
                let target = self.target(&self.plan.target)?;
                let same = self.reads.active.as_ref().is_some_and(|(_, _, current)| {
                    current.generation == challenge.generation
                        && current.nonce == challenge.nonce
                        && self.same_binding(&current.binding, &challenge.binding)
                });
                if same {
                    return Ok(());
                }
                let current = self
                    .current_route(target)
                    .is_some_and(|(_, _, binding)| self.same_binding(binding, &challenge.binding));
                if !current || challenge.generation < self.reads.last_generation {
                    self.note(
                        ReasonCode::ChallengeUnconfirmed,
                        event,
                        Observation::FreshChallenge,
                    );
                    return Ok(());
                }

                // A verified rotation retires the old challenge even when the new one has no grant.
                let unused = self.reads.observed_nonces.insert(challenge.nonce.clone());
                let advancing = challenge.generation > self.reads.last_generation;
                self.reads.last_generation = challenge.generation;
                self.reads.active = None;
                if let Err(code) = self.read_plan_approval(target, event.at) {
                    let blocked = self.read_finding(code, vec![event.id.clone()], event.at);
                    self.result.findings.push(blocked);
                } else if advancing && unused {
                    self.reads
                        .issued
                        .insert(challenge.generation, (event.id.clone(), challenge.clone()));
                    self.reads.active = Some((event.seq, event.id.clone(), challenge.clone()));
                } else {
                    self.note(
                        ReasonCode::ChallengeUnconfirmed,
                        event,
                        Observation::FreshChallenge,
                    );
                }
            }
            EventKind::GuestReply { challenge, entry }
            | EventKind::HostArtifact { challenge, entry } => {
                self.apply_read(event, challenge, entry, event.actor == Actor::GuestObserver)?;
            }
            EventKind::ReadSummary {
                challenge,
                manifest,
                count,
            } => {
                let target = self.target(&self.plan.target)?;
                if !self.challenge_active(challenge) || self.current_route(target).is_none() {
                    self.note(
                        ReasonCode::StaleGuestEvidence,
                        event,
                        Observation::FreshChallenge,
                    );
                } else if manifest != &self.plan.manifest
                    || usize::try_from(*count) != Ok(self.reads.complete.len())
                {
                    self.reads.failed = true;
                    self.note(
                        ReasonCode::ManifestMismatch,
                        event,
                        Observation::IndependentArtifactVerification,
                    );
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn lose_holder(&mut self, event: &Event) {
        if let Some(holder) = &mut self.host.holder {
            holder.seq = event.seq;
            holder.id = event.id.clone();
            holder.state = HolderState::Lost;
        } else {
            self.host.holder = Some(Holder {
                seq: event.seq,
                acquired_seq: 0,
                id: event.id.clone(),
                instance: None,
                generation: 0,
                state: HolderState::Lost,
            });
        }
        self.host.route = None;
        self.reads.active = None;
    }

    fn apply_route(&mut self, event: &Event, binding: &Binding) {
        let exact = self
            .host
            .route
            .as_ref()
            .is_some_and(|(_, _, current)| self.same_binding(current, binding));
        if exact {
            return;
        }
        let can_bind = self.matches_plan(binding)
            && binding.route_generation > self.host.route_generation
            && self.host.holder.as_ref().is_some_and(|holder| {
                holder.state == HolderState::Held && holder.generation == binding.holder_generation
            });
        self.host.route_generation = self.host.route_generation.max(binding.route_generation);
        self.reads.active = None;
        if can_bind {
            self.host.invalid_route = None;
            self.host.route = Some((event.seq, event.id.clone(), binding.clone()));
        } else {
            self.host.invalid_route = Some(event.id.clone());
            self.host.route = None;
            self.note(
                ReasonCode::RouteUnconfirmed,
                event,
                Observation::CurrentRoute,
            );
        }
    }

    fn current_route(&self, target: &Target) -> Option<&(u64, Id, Binding)> {
        let (seq, _, binding) = self.host.route.as_ref()?;
        let holder = self.host.holder.as_ref()?;
        let last_change = self.last_change(target);
        (holder.state == HolderState::Held
            && holder.generation == binding.holder_generation
            && *seq > last_change.max(holder.seq)
            && self.host.live_after(last_change) == Some(true)
            && self.pending(target).is_empty())
        .then_some(self.host.route.as_ref()?)
    }

    fn challenge_active(&self, challenge: &Challenge) -> bool {
        self.reads.active.as_ref().is_some_and(|(_, _, current)| {
            current.generation == challenge.generation
                && current.nonce == challenge.nonce
                && self.same_binding(&current.binding, &challenge.binding)
        })
    }

    fn apply_read(
        &mut self,
        event: &Event,
        challenge: &Challenge,
        entry: &ManifestEntry,
        guest: bool,
    ) -> Result<(), ReasonCode> {
        let target = self.target(&self.plan.target)?;
        if !self.challenge_active(challenge) || self.current_route(target).is_none() {
            let known = self
                .reads
                .issued
                .get(&challenge.generation)
                .is_some_and(|(_, issued)| {
                    issued.nonce == challenge.nonce
                        && self.same_binding(&issued.binding, &challenge.binding)
                });
            let previous = self
                .reads
                .seen
                .get(&(challenge.generation, entry.item.clone()))
                .and_then(|evidence| {
                    if guest {
                        evidence.guest.as_ref()
                    } else {
                        evidence.artifact.as_ref()
                    }
                });
            if let Some((previous_id, previous)) = previous.filter(|_| known) {
                if previous != entry {
                    self.reads.failed = true;
                    self.reads.complete.remove(&entry.item);
                    self.result.findings.push(finding(
                        ReasonCode::ConflictingReadEvidence,
                        None,
                        vec![previous_id.clone(), event.id.clone()],
                        Observation::IndependentArtifactVerification,
                    ));
                }
            } else {
                self.note(
                    ReasonCode::StaleGuestEvidence,
                    event,
                    Observation::FreshChallenge,
                );
            }
            return Ok(());
        }

        let already_observed = self
            .reads
            .seen
            .get(&(challenge.generation, entry.item.clone()))
            .is_some_and(|evidence| evidence.guest.is_some());
        if !already_observed && let Err(code) = self.read_plan_approval(target, event.at) {
            let blocked = self.read_finding(code, vec![event.id.clone()], event.at);
            self.result.findings.push(blocked);
            return Ok(());
        }
        let expected = self
            .plan
            .manifest_entries
            .iter()
            .find(|known| known.item == entry.item);
        let evidence = self
            .reads
            .seen
            .entry((challenge.generation, entry.item.clone()))
            .or_default();
        let side = if guest {
            &mut evidence.guest
        } else {
            &mut evidence.artifact
        };
        let conflicting = side.as_ref().is_some_and(|(_, previous)| previous != entry);
        let invalid = expected != Some(entry);
        if conflicting || invalid {
            let ids = std::iter::once(event.id.clone())
                .chain(
                    evidence
                        .guest
                        .iter()
                        .chain(evidence.artifact.iter())
                        .map(|(id, _)| id.clone()),
                )
                .collect();
            self.reads.failed = true;
            self.reads.complete.remove(&entry.item);
            self.result.findings.push(finding(
                if conflicting {
                    ReasonCode::ConflictingReadEvidence
                } else {
                    ReasonCode::ManifestMismatch
                },
                None,
                ids,
                Observation::IndependentArtifactVerification,
            ));
            return Ok(());
        }
        side.get_or_insert_with(|| (event.id.clone(), entry.clone()));
        if evidence.guest.is_some() && evidence.artifact.is_some() && !self.reads.failed {
            self.reads.complete.insert(entry.item.clone());
        }
        Ok(())
    }

    pub(super) fn recovery_confirmed(&self) -> bool {
        let Ok(target) = self.target(&self.plan.target) else {
            return false;
        };
        self.plan.restore_required
            && self.pending(target).is_empty()
            && !self.human_in_flight()
            && (self.last_change(target) != 0 || !self.reads.complete.is_empty())
            && self.host.release_after(self.last_acquire(target), true)
            && {
                let boundary = self
                    .host
                    .recovery_boundary(self.last_change(target).max(self.last_human_change));
                self.host.live_after(boundary) == Some(false)
                    && self.host.saved_after(boundary) == Some(&self.plan.baseline)
            }
    }

    pub(super) fn set_observation_results(&mut self) {
        self.result.saved_config = observation_axis(self.host.saved.as_ref(), |value| {
            value == &self.plan.baseline
        });
        self.result.live_attachment = observation_axis(self.host.live.as_ref(), |value| *value);
        self.result.holder = self
            .host
            .holder
            .as_ref()
            .map_or_else(empty_axis, |holder| Axis {
                state: match holder.state {
                    HolderState::Held => ObservedState::Confirmed,
                    HolderState::Lost => ObservedState::Unavailable,
                    HolderState::Released | HolderState::NoneObserved => ObservedState::Other,
                },
                evidence: Some(holder.id.clone()),
            });
        self.result.restore = if self.recovery_confirmed() && !self.integrity_hold {
            ObservedState::Confirmed
        } else if self.result.saved_config.state == ObservedState::Unavailable
            || self.result.live_attachment.state == ObservedState::Unavailable
        {
            ObservedState::Unavailable
        } else {
            ObservedState::Unconfirmed
        };
        self.result.read_completed = self.reads.complete.iter().cloned().collect();
        self.result.read_state = if self.reads.failed {
            ReadState::Failed
        } else if self.reads.complete.len() == self.plan.manifest_entries.len() {
            ReadState::ReadDone
        } else {
            ReadState::Incomplete
        };
    }

    pub(super) fn new_trial_work_stopped(&self) -> bool {
        self.reads.failed || self.host.has_released_holder() || self.wait_open
    }

    fn read_plan_approval(&self, target: &Target, time: u64) -> Result<&'a Approval, ReasonCode> {
        let stage_ready = self.plan.read_requires_staged.iter().all(|key| {
            self.operations.get(key).is_some_and(|operation| {
                operation.quiesced
                    && operation
                        .terminal
                        .as_ref()
                        .is_some_and(|(_, outcome)| *outcome == TerminalOutcome::Succeeded)
                    && operation
                        .stage_observed
                        .as_ref()
                        .is_some_and(|(seq, _)| *seq > operation.terminal_seq)
            })
        });
        if !stage_ready {
            return Err(ReasonCode::StageUnconfirmed);
        }
        let item = self.planned_read().ok_or(ReasonCode::ApprovalMissing)?;
        if self.target(&item.target)? != target {
            return Err(ReasonCode::ScopeMismatch);
        }
        let declared_bytes: u128 = self
            .plan
            .manifest_entries
            .iter()
            .map(|entry| u128::from(entry.length))
            .sum();
        if u128::from(item.bytes) < declared_bytes {
            return Err(ReasonCode::ApprovalLimit);
        }
        self.approval(item, target, time)
    }

    fn planned_read(&self) -> Option<&'a PlanItem> {
        self.plan
            .operations
            .iter()
            .find(|item| item.run == self.plan.run && item.operation == OperationKind::Read)
    }

    fn read_finding(&self, code: ReasonCode, evidence: Vec<Id>, at: u64) -> Finding {
        let item = self.planned_read();
        let mut blocked = finding(
            code,
            item.map(|item| item.key.clone()),
            evidence,
            Self::required_for_operation(code),
        );
        if let Some(item) = item {
            blocked = self.with_approval(blocked, item, at);
        }
        blocked
    }

    pub(super) fn propose_reads(&mut self, as_of: u64, target: &Target) {
        if self.result.read_state != ReadState::Incomplete
            || self.host.live_value() == Some(false)
            || self.new_trial_work_stopped()
        {
            return;
        }
        let block = if self.host.live_after(self.last_change(target)) != Some(true) {
            Some((
                ReasonCode::LiveUnconfirmed,
                Observation::LiveAttachmentAfterLastChange,
            ))
        } else if self
            .host
            .holder
            .as_ref()
            .is_none_or(|holder| holder.state != HolderState::Held)
        {
            Some((
                ReasonCode::HolderUnconfirmed,
                Observation::HolderIdentityAndGeneration,
            ))
        } else if self.current_route(target).is_none() {
            Some((ReasonCode::RouteUnconfirmed, Observation::CurrentRoute))
        } else if self
            .reads
            .active
            .as_ref()
            .is_none_or(|(seq, _, _)| *seq <= self.last_change(target))
        {
            Some((
                ReasonCode::ChallengeUnconfirmed,
                Observation::FreshChallenge,
            ))
        } else {
            self.read_plan_approval(target, as_of)
                .err()
                .map(|code| (code, Self::required_for_operation(code)))
        };
        if let Some((code, need)) = block {
            let mut blocked = self.read_finding(code, self.host.evidence_ids().collect(), as_of);
            blocked.required_observation = Some(need);
            self.result.findings.push(blocked);
        } else if let (Ok(approval), Some((_, _, challenge))) =
            (self.read_plan_approval(target, as_of), &self.reads.active)
        {
            self.result.read_work = Some(ReadWork {
                approval: approval.id.clone(),
                approval_version: approval.version,
                challenge: challenge.clone(),
                pending_items: self
                    .plan
                    .manifest_entries
                    .iter()
                    .map(|entry| entry.item.clone())
                    .filter(|id| !self.reads.complete.contains(id))
                    .collect(),
            });
        }
    }

    pub(super) fn manual_dispatch_ready(
        &self,
        step: &HumanStep,
        item: &PlanItem,
        target: &Target,
        as_of: u64,
    ) -> Result<(), ReasonCode> {
        if self.target(&item.target)? != target {
            return Err(ReasonCode::ScopeMismatch);
        }
        if !self.pending(target).is_empty() {
            return Err(ReasonCode::PendingRequest);
        }
        if !self.host.release_after(self.last_acquire(target), false) {
            return Err(ReasonCode::ReleaseUnconfirmed);
        }
        let boundary = self
            .host
            .recovery_boundary(self.last_change(target).max(self.last_human_change));
        let saved_baseline = self.host.saved_after(boundary) == Some(&self.plan.baseline);
        match (item.operation, step.expected_observation) {
            (OperationKind::Restore, Observation::SavedBaselineAfterLastChange) => {
                if self.host.live_after(boundary) != Some(false) {
                    return Err(ReasonCode::LiveUnconfirmed);
                }
                if saved_baseline || self.host.saved_evidence_after(boundary).is_none() {
                    return Err(ReasonCode::SavedUnconfirmed);
                }
            }
            (OperationKind::Detach, Observation::LiveAttachmentAfterLastChange) => {
                if !saved_baseline {
                    return Err(ReasonCode::SavedUnconfirmed);
                }
                if self.host.live_after(boundary) != Some(true) {
                    return Err(ReasonCode::LiveUnconfirmed);
                }
            }
            _ => return Err(ReasonCode::InvalidInput),
        }
        self.approval(item, target, as_of)?;
        Ok(())
    }

    pub(super) fn propose_human(&mut self, as_of: u64, target: &Target) {
        if !self.plan.restore_required {
            return;
        }
        let boundary = self
            .host
            .recovery_boundary(self.last_change(target).max(self.last_human_change));
        let saved_confirmed = self.host.saved_after(boundary) == Some(&self.plan.baseline);
        let detached = self.host.live_after(boundary) == Some(false);
        if !saved_confirmed {
            self.result.findings.push(finding(
                ReasonCode::SavedUnconfirmed,
                None,
                self.host
                    .saved
                    .iter()
                    .map(|saved| saved.id.clone())
                    .collect(),
                Observation::SavedBaselineAfterLastChange,
            ));
        }
        if !detached {
            self.result.findings.push(finding(
                ReasonCode::LiveUnconfirmed,
                None,
                self.host.live.iter().map(|live| live.id.clone()).collect(),
                Observation::LiveAttachmentAfterLastChange,
            ));
        }
        if !self.host.release_after(self.last_acquire(target), true) {
            self.result.findings.push(finding(
                ReasonCode::ReleaseUnconfirmed,
                None,
                self.host
                    .holder
                    .iter()
                    .map(|holder| holder.id.clone())
                    .collect(),
                Observation::MatchingHolderRelease,
            ));
        }
        let Some(step) = &self.plan.human_step else {
            return;
        };
        let Some(item) = self
            .plan
            .operations
            .iter()
            .find(|item| item.key == step.operation)
        else {
            return;
        };
        let mut question_needed = false;
        if !self.wait_notice && !self.wait_response {
            match self.manual_dispatch_ready(step, item, target, as_of) {
                Ok(()) => question_needed = true,
                Err(code) => {
                    let blocked = finding(
                        code,
                        Some(item.key.clone()),
                        self.host.evidence_ids().collect(),
                        Self::required_for_operation(code),
                    );
                    self.result
                        .findings
                        .push(self.with_approval(blocked, item, as_of));
                }
            }
        }
        if self.wait_open || question_needed {
            self.result.human_wait = Some(HumanWaitState {
                step: step.clone(),
                question_needed,
            });
        }
        let (code, required) = if self.human_in_flight() {
            (
                ReasonCode::HumanOutcomeUnconfirmed,
                Observation::ManualOperationTerminal,
            )
        } else if question_needed {
            (ReasonCode::HumanActionPending, step.expected_observation)
        } else {
            return;
        };
        self.result.findings.push(finding(
            code,
            Some(item.key.clone()),
            self.host.evidence_ids().collect(),
            required,
        ));
    }
}

fn observation_axis<T>(
    observation: Option<&Observed<T>>,
    is_expected: impl FnOnce(&T) -> bool,
) -> Axis {
    observation.map_or_else(empty_axis, |observation| Axis {
        state: match &observation.value {
            None => ObservedState::Unavailable,
            Some(value) if is_expected(value) => ObservedState::Confirmed,
            Some(_) => ObservedState::Other,
        },
        evidence: Some(observation.id.clone()),
    })
}
