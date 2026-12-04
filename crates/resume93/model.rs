use serde::{Deserialize, Serialize};

pub const MAX_JSON_BYTES: usize = 512 * 1024;
pub const MAX_EVENTS: usize = 1024;
pub const MAX_ENTRIES: usize = 128;

/// A bounded, opaque reference to synthetic IDs and evidence, without paths or commands.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Id(String);

impl TryFrom<String> for Id {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty()
            || value.len() > 128
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
        {
            return Err("invalid opaque identifier");
        }
        Ok(Self(value))
    }
}

impl Id {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub host: Id,
    pub vm: Id,
    pub device: Id,
    pub range_start: u64,
    pub range_length: u64,
    pub role: Id,
}

impl Target {
    pub(crate) fn end(&self) -> Option<u64> {
        (self.range_length != 0).then_some(())?;
        self.range_start.checked_add(self.range_length)
    }

    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        self.host == other.host
            && self.device == other.device
            && self.end().is_some_and(|end| other.range_start < end)
            && other.end().is_some_and(|end| self.range_start < end)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Alias {
    pub id: Id,
    pub target: Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Attach,
    Stage,
    Read,
    Detach,
    Restore,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanItem {
    pub key: Id,
    pub run: Id,
    pub target: Id,
    pub operation: OperationKind,
    pub arguments: Id,
    pub approval: Id,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestEntry {
    pub item: Id,
    pub length: u64,
    pub digest: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HumanStep {
    pub id: Id,
    pub operation: Id,
    pub reason: Id,
    pub expected_observation: Observation,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub run: Id,
    pub version: Id,
    pub source_sha: Id,
    pub target: Id,
    pub aliases: Vec<Alias>,
    pub baseline: Id,
    pub restore_required: bool,
    pub approval_owner: Id,
    pub operations: Vec<PlanItem>,
    pub guest_source: Id,
    pub manifest: Id,
    pub manifest_entries: Vec<ManifestEntry>,
    #[serde(default)]
    pub read_requires_staged: Vec<Id>,
    pub human_step: Option<HumanStep>,
    pub independent_work: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub id: Id,
    pub version: u32,
    pub targets: Vec<Id>,
    pub operations: Vec<OperationKind>,
    pub max_uses: u32,
    pub max_bytes: u64,
    pub owner: Id,
    pub statement: Id,
    pub statement_digest: Id,
    pub issued_at: u64,
    pub expires_at: Option<u64>,
    pub revoked_at: Option<u64>,
    pub stops: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    /// Opaque fixture authority's latest confirmed revision; None means unavailable.
    pub confirmed_revision: Option<u64>,
    pub as_of: u64,
    pub events: Vec<Event>,
    pub confirmation: Option<LedgerConfirmation>,
}

/// Exact synthetic authority snapshot, independent of the replay input.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerConfirmation {
    pub plan: Plan,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeInput {
    pub plan: Plan,
    pub approvals: Vec<Approval>,
    pub ledger: Ledger,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub key: Id,
    pub operation_id: Id,
    pub run: Id,
    pub target: Id,
    pub arguments: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub run: Id,
    pub target: Id,
    pub boot: Id,
    pub session: Id,
    pub route: Id,
    pub route_generation: u64,
    pub holder_generation: u64,
    pub manifest: Id,
    pub source: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Challenge {
    pub nonce: Id,
    pub generation: u64,
    pub binding: Binding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    Ledger,
    ApprovalOwner,
    HostObserver,
    GuestObserver,
    HolderObserver,
    Human,
    IndependentWorker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalOutcome {
    Succeeded,
    Failed,
    NeverWillRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EventKind {
    Prepared {
        attempt: Attempt,
    },
    Reserved {
        attempt: Attempt,
        approval_version: u32,
        expected_revision: u64,
    },
    Receipt {
        key: Id,
        operation_id: Id,
        request: Id,
        completion: bool,
    },
    Terminal {
        key: Id,
        operation_id: Id,
        outcome: TerminalOutcome,
        issuer_quiesced: bool,
    },
    RequestUnavailable {
        key: Id,
        operation_id: Id,
    },
    ApprovalStopped {
        approval: Id,
        stop: Id,
    },
    Live {
        target: Id,
        attached: Option<bool>,
    },
    Saved {
        target: Id,
        baseline: Option<Id>,
    },
    Holder {
        target: Id,
        instance: Id,
        generation: u64,
    },
    HolderLost {
        target: Id,
        instance: Id,
        generation: u64,
    },
    NoHolder {
        target: Id,
    },
    Released {
        target: Id,
        instance: Id,
        generation: u64,
        requests_drained: bool,
    },
    Route {
        binding: Binding,
    },
    ChallengeIssued {
        challenge: Challenge,
    },
    GuestReply {
        challenge: Challenge,
        entry: ManifestEntry,
    },
    HostArtifact {
        challenge: Challenge,
        entry: ManifestEntry,
    },
    Staged {
        key: Id,
        operation_id: Id,
        arguments: Id,
    },
    ReadSummary {
        challenge: Challenge,
        manifest: Id,
        count: u32,
    },
    HumanWait {
        step: Id,
    },
    HumanNotice {
        step: Id,
        renotification: bool,
    },
    HumanResponded {
        step: Id,
        operation_terminal: bool,
    },
    IndependentCompleted {
        work: Id,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub seq: u64,
    pub id: Id,
    pub at: u64,
    pub actor: Actor,
    pub evidence: Id,
    pub record: EventKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Progress,
    Track,
    WaitForHuman,
    Hold,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonCode {
    InvalidInput,
    UnknownLedgerRevision,
    LedgerRevisionMismatch,
    LedgerContentMismatch,
    ConflictingEventId,
    InvalidLedgerOrder,
    WrongEvidenceActor,
    UnknownOperation,
    OperationConflict,
    ScopeUnknown,
    ScopeMismatch,
    ApprovalMissing,
    ApprovalVersionMismatch,
    ApprovalRevoked,
    ApprovalExpired,
    ApprovalStopped,
    ApprovalLimit,
    ApprovalScopeUnsupported,
    PendingRequest,
    RequestUnavailable,
    ConflictingTerminalEvidence,
    HolderUnconfirmed,
    ReleaseUnconfirmed,
    SavedUnconfirmed,
    LiveUnconfirmed,
    RouteUnconfirmed,
    StageUnconfirmed,
    TrialWorkStopped,
    ChallengeUnconfirmed,
    StaleGuestEvidence,
    ConflictingReadEvidence,
    ManifestMismatch,
    HumanActionPending,
    HumanOutcomeUnconfirmed,
    NoPreparedOperation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Observation {
    InputContract,
    LatestLedgerRevision,
    LedgerIntegrity,
    CanonicalTarget,
    CurrentApproval,
    ExistingRequestTerminalAndIssuerQuiesced,
    HolderIdentityAndGeneration,
    MatchingHolderRelease,
    SavedBaselineAfterLastChange,
    LiveAttachmentAfterLastChange,
    CurrentRoute,
    FreshChallenge,
    IndependentArtifactVerification,
    IndependentStageVerification,
    AppropriatePreparation,
    ManualOperationTerminal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub code: ReasonCode,
    pub operation: Option<Id>,
    pub evidence: Vec<Id>,
    pub required_observation: Option<Observation>,
    pub responsible_actor: Option<Actor>,
    pub approval: Option<ApprovalEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApprovalEvidence {
    pub id: Id,
    pub version: u32,
    pub statement: Id,
    pub statement_digest: Id,
    pub expires_at: Option<u64>,
    pub revoked_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProposedOperation {
    pub expected_log_revision: u64,
    pub item: PlanItem,
    pub canonical_target: Target,
    pub approval_version: u32,
    pub operation_id: Id,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservedState {
    Unconfirmed,
    Unavailable,
    Confirmed,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Axis {
    pub state: ObservedState,
    pub evidence: Option<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadState {
    Incomplete,
    Failed,
    ReadDone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OperationState {
    pub item: PlanItem,
    pub operation_id: Id,
    pub prepared: Id,
    pub reserved: Option<Id>,
    pub receipts: Vec<RequestReceipt>,
    pub terminal: Option<Id>,
    pub issuer_quiesced: bool,
    pub outcome: Option<TerminalOutcome>,
    pub postcondition: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestReceipt {
    pub request: Id,
    pub completion: bool,
    pub evidence: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReadWork {
    pub approval: Id,
    pub approval_version: u32,
    pub pending_items: Vec<Id>,
    pub challenge: Challenge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HumanWaitState {
    pub step: HumanStep,
    pub question_needed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Metrics {
    pub questions: usize,
    pub renotifications: usize,
    pub owner_responses: usize,
    pub pending_human_steps: usize,
    pub reservation_events: usize,
    pub repeated_reservations: usize,
    pub unresolved_reservations: usize,
    pub independent_completed_while_waiting: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResumeDecision {
    pub decision: Decision,
    pub examined_revision: u64,
    pub saved_config: Axis,
    pub live_attachment: Axis,
    pub holder: Axis,
    pub restore: ObservedState,
    pub read_state: ReadState,
    pub read_completed: Vec<Id>,
    pub evidence: Vec<Id>,
    pub findings: Vec<Finding>,
    pub operations: Vec<OperationState>,
    pub proposals: Vec<ProposedOperation>,
    pub read_work: Option<ReadWork>,
    pub human_wait: Option<HumanWaitState>,
    pub independent_available: Vec<Id>,
    pub independent_completed: Vec<Id>,
    pub metrics: Metrics,
}
