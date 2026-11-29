//! Dependency-aware mod isolation for one installed host.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use ephervex_download::OperationReporter;
use ephervex_model::{AbsentModPolicy, InstanceId, ServerId, SnapshotId};
use ephervex_storage::{
    ClientCommitWarning, ClientRecord, DuplicateClient, FileDisposition, ServerCommitWarning,
};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::dependencies::{ModGraph, RequirementKnowledge};
use crate::isolation_servers::{
    IsolationFollowedServer, IsolationServerPlan, IsolationServerResult, IsolationUnreachedServer,
};
use crate::mods::SecondCopies;
use crate::{
    App, CoreError, CoreResult, InstalledHost, ModPresence, SnapshotError, SnapshotOrigin,
};

const ISOLATION_VERSION: u32 = 2;

/// Appended to the original's name when the caller does not name the instance
/// made from an isolation result.
const RESULT_INSTANCE_NAME_SUFFIX: &str = " (isolation result)";

/// A suspect the user can test, together with everything it requires.
///
/// Every enabled mod outside the pinned closure is its own candidate, including
/// one that another candidate requires. Only mods that require each other are
/// merged, under their lexicographically first path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IsolationCandidate {
    pub root: PathBuf,
    pub name: String,
    pub closure: Vec<PathBuf>,
}

/// A required dependency whose jar is unavailable.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IsolationMissingDependency {
    pub required_by: PathBuf,
    /// What to call the mod that requires it.
    #[serde(default)]
    pub required_by_name: String,
    /// The dependency's remembered catalog title, else the id the catalog gave.
    pub dependency: String,
}

/// A mod whose requirements cannot all be known.
///
/// A round cannot be kept loadable around what is not known, so a session
/// includes such mods only after an explicit acknowledgement.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IsolationUnknownRequirements {
    pub path: PathBuf,
    pub name: String,
    /// Required mod ids that no jar here provides. Empty when the jar carries
    /// no metadata the host's loader reads and no catalog recorded what it
    /// requires.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unprovided: Vec<String>,
}

/// A server linked to the client being isolated.
///
/// A session changes it only when the request names it, and then keeps its
/// mods in step with each round. The gaps below are the server's own: they
/// need the same acknowledgement as the client's when the server joins.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IsolationLinkedServer {
    pub id: String,
    pub name: String,
    /// Only an installed server can be kept in step with a session.
    #[serde(default)]
    pub installed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unrecorded: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<IsolationUnknownRequirements>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<IsolationMissingDependency>,
}

/// An offline plan derived from the shared dependency graph and the
/// requirements each jar declares.
///
/// Two plans for one host are equal exactly when nothing the plan depends on
/// changed, which is what lets a frontend tell that a setup has gone stale.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IsolationPlan {
    pub pinned: Vec<PathBuf>,
    pub pinned_closure: Vec<PathBuf>,
    pub candidates: Vec<IsolationCandidate>,
    pub available: Vec<PathBuf>,
    pub initially_enabled: Vec<PathBuf>,
    pub unrecorded: Vec<PathBuf>,
    #[serde(default)]
    pub unknown: Vec<IsolationUnknownRequirements>,
    pub missing: Vec<IsolationMissingDependency>,
    pub linked_servers: Vec<IsolationLinkedServer>,
}

impl IsolationPlan {
    /// Every candidate root.
    pub(crate) fn roots(&self) -> Vec<PathBuf> {
        self.candidates
            .iter()
            .map(|candidate| candidate.root.clone())
            .collect()
    }

    /// Recomputes a configuration as a union of complete required closures.
    /// A shared library stays enabled whenever any selected root requires it.
    pub fn enabled_for(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut enabled: BTreeSet<_> = self.pinned_closure.iter().cloned().collect();
        for candidate in &self.candidates {
            if roots.contains(&candidate.root) {
                enabled.extend(candidate.closure.iter().cloned());
            }
        }
        enabled.into_iter().collect()
    }

    /// The suspects that `selected` enables, itself included.
    fn required_by(&self, suspects: &[PathBuf], selected: &[PathBuf]) -> Vec<PathBuf> {
        let closures = self.closures();
        let required: BTreeSet<&Path> = selected
            .iter()
            .filter_map(|root| closures.get(root.as_path()))
            .flatten()
            .copied()
            .collect();
        suspects
            .iter()
            .filter(|root| required.contains(root.as_path()))
            .cloned()
            .collect()
    }

    /// The suspects left after removing `removed` and every suspect requiring one of them.
    fn without_dependents(&self, suspects: &[PathBuf], removed: &[PathBuf]) -> Vec<PathBuf> {
        let closures = self.closures();
        suspects
            .iter()
            .filter(|root| {
                !removed.contains(root)
                    && closures.get(root.as_path()).is_none_or(|closure| {
                        !removed.iter().any(|r| closure.contains(r.as_path()))
                    })
            })
            .cloned()
            .collect()
    }

    /// The members of `roots` that no other member requires.
    fn outermost(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        let closures = self.closures();
        roots
            .iter()
            .filter(|root| {
                !roots.iter().any(|other| {
                    other != *root
                        && closures
                            .get(other.as_path())
                            .is_some_and(|closure| closure.contains(root.as_path()))
                })
            })
            .cloned()
            .collect()
    }

    fn closures(&self) -> BTreeMap<&Path, BTreeSet<&Path>> {
        self.candidates
            .iter()
            .map(|candidate| {
                (
                    candidate.root.as_path(),
                    candidate.closure.iter().map(PathBuf::as_path).collect(),
                )
            })
            .collect()
    }
}

/// Settings chosen before an isolation session changes the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationRequest {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<PathBuf>,
    #[serde(default)]
    pub accept_unrecorded: bool,
    /// Continue even when a declared required dependency is unavailable.
    ///
    /// The missing edge cannot be included in a tested closure, so accepting
    /// it marks the session and result as reduced confidence.
    #[serde(default)]
    pub accept_missing: bool,
    /// Continue even when what some mods require cannot be known.
    ///
    /// A round may then leave out something such a mod needs, so accepting it
    /// marks the session and result as reduced confidence.
    #[serde(default)]
    pub accept_unknown: bool,
    /// Linked servers whose mods follow every round of a client session.
    ///
    /// A server not named here is listed and left alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linked_servers: Vec<ServerId>,
}

/// The observation made after testing one configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundAnswer {
    Reproduced,
    DidNotReproduce,
    /// The configuration could not be tested, for example because the game did
    /// not start. It narrows nothing and proves nothing.
    CouldNotTest,
}

impl RoundAnswer {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reproduced => "reproduced",
            Self::DidNotReproduce => "did_not_reproduce",
            Self::CouldNotTest => "could_not_test",
        }
    }
}

/// Which deterministic ddmin configuration a round represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationRoundKind {
    Subset,
    Complement,
    Confirmation,
}

impl IsolationRoundKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Subset => "subset",
            Self::Complement => "complement",
            Self::Confirmation => "confirmation",
        }
    }
}

/// One exact configuration the user should launch and test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationRound {
    pub index: u32,
    pub kind: IsolationRoundKind,
    pub granularity: usize,
    pub group_index: usize,
    pub group_count: usize,
    pub enabled_roots: Vec<PathBuf>,
    pub enabled: Vec<PathBuf>,
    pub disabled: Vec<PathBuf>,
    /// Candidates the user kept enabled in this round only, beyond what the
    /// search chose. The round's answer describes the configuration with them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<PathBuf>,
}

/// A pair of observations that cannot both describe a monotonic reproduction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundContradiction {
    /// The earlier round that reproduced the issue, or `None` when the
    /// conflict is with the premise that the starting configuration does.
    #[serde(with = "starting_configuration_round")]
    pub reproducing_round: Option<u32>,
    pub conflicting_round: u32,
}

/// Stores the starting configuration as round 0, which no round ever has, so
/// the session format stays a plain number.
mod starting_configuration_round {
    use serde::{Deserialize, Deserializer, Serializer};

    // serde's `with` hook fixes this signature.
    #[allow(clippy::ref_option, clippy::trivially_copy_pass_by_ref)]
    pub(super) fn serialize<S: Serializer>(
        round: &Option<u32>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(round.unwrap_or(0))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<u32>, D::Error> {
        Ok(Some(u32::deserialize(deserializer)?).filter(|round| *round != 0))
    }
}

/// A completed observation retained for audit and undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationRoundRecord {
    #[serde(flatten)]
    pub round: IsolationRound,
    pub answer: RoundAnswer,
    pub answered_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contradiction: Option<RoundContradiction>,
    search_before: SearchState,
}

/// How strong a completed result is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationConfidence {
    /// Removing any one remaining candidate, together with the candidates that
    /// require it, stopped the issue.
    OneMinimal,
    /// The search reached its last configuration without proving that every
    /// remaining candidate is needed: zero or one candidate was left, a
    /// confirmation round with candidates kept for it reproduced, or some
    /// round could not be tested.
    SmallestReached,
}

impl IsolationConfidence {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneMinimal => "one_minimal",
            Self::SmallestReached => "smallest_reached",
        }
    }
}

/// The configuration ddmin has finished narrowing to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationOutcome {
    /// Every candidate still enabled, including those only required by another.
    pub roots: Vec<PathBuf>,
    pub enabled: Vec<PathBuf>,
    pub disabled: Vec<PathBuf>,
    pub confidence: IsolationConfidence,
}

/// The persisted session. Its intended configuration is sufficient to repair
/// an interrupted batch by applying it again.
// One flag per acknowledgement is the persisted document's shape.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationSession {
    pub host_kind: String,
    pub host_id: String,
    pub started_at: DateTime<Utc>,
    pub safety_snapshot: SnapshotId,
    pub plan: IsolationPlan,
    pub accepted_unrecorded: bool,
    #[serde(default)]
    pub accepted_missing: bool,
    #[serde(default)]
    pub accepted_unknown: bool,
    pub reduced_confidence: bool,
    pub suspects: Vec<PathBuf>,
    pub granularity: usize,
    pub history: Vec<IsolationRoundRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_round: Option<IsolationRound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contradiction: Option<RoundContradiction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<IsolationOutcome>,
    /// The linked servers the session changes, each with its own safety snapshot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub followed_servers: Vec<IsolationFollowedServer>,
    search: SearchState,
}

impl IsolationSession {
    /// The exact configuration that resume must idempotently reapply.
    #[must_use]
    pub fn intended_enabled(&self) -> &[PathBuf] {
        if let Some(round) = &self.current_round {
            &round.enabled
        } else if let Some(outcome) = &self.outcome {
            &outcome.enabled
        } else if let Some(round) = self.history.last() {
            &round.round.enabled
        } else {
            &self.plan.initially_enabled
        }
    }

    /// Whether the result cannot be presented as proven: a dependency gap was
    /// acknowledged at the start, or a round could not be tested.
    #[must_use]
    pub fn confidence_is_reduced(&self) -> bool {
        self.reduced_confidence
            || self
                .history
                .iter()
                .any(|record| record.answer == RoundAnswer::CouldNotTest)
    }

    /// The report `finish` would return for the outcome waiting to be kept.
    #[must_use]
    pub fn pending_report(&self) -> Option<IsolationReport> {
        self.outcome
            .as_ref()
            .map(|outcome| report_for(self, outcome))
    }
}

/// What an operation leaves the workflow waiting for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum IsolationStep {
    AwaitingAnswer(IsolationRound),
    Complete(IsolationOutcome),
    Contradiction(RoundContradiction),
}

/// One root and the closure that is part of the final reproduction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationResultCandidate {
    pub root: PathBuf,
    pub name: String,
    pub closure: Vec<PathBuf>,
}

/// What reconciling a host with its isolation session had to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationReconciliation {
    /// The host's mods already matched the intended configuration.
    AlreadyApplied,
    /// The intended configuration was reapplied through resume.
    Reapplied,
}

/// What canceling a session restored, and what the user should hear about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationCancel {
    /// Conditions on the restored client metadata. The restore is in effect
    /// either way.
    pub warnings: Vec<ClientCommitWarning>,
    /// Conditions on the restored server metadata.
    pub server_warnings: Vec<ServerCommitWarning>,
    /// Followed servers whose files could not be reached, so they were not
    /// restored. Their safety snapshots keep their starting state.
    pub unreached: Vec<IsolationUnreachedServer>,
}

/// What turning an isolation result into an instance produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationSplit {
    /// The new instance, holding only the mods the result left enabled.
    pub instance: ClientRecord,
    /// What restoring the original instance brought back.
    pub restore: IsolationCancel,
}

/// Final report returned after the durable session marker is removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationReport {
    pub safety_snapshot: SnapshotId,
    /// Remaining candidates that no other remaining candidate requires.
    pub remaining_candidates: Vec<IsolationResultCandidate>,
    /// Roots pinned at the start or during the session. Once pinned they were
    /// never tested for removal.
    pub pinned: Vec<PathBuf>,
    /// Files the pinned roots require. They were never tested for removal.
    pub pinned_dependencies: Vec<PathBuf>,
    /// Files kept only because a remaining candidate requires them.
    pub required_dependencies: Vec<PathBuf>,
    pub excluded_roots: Vec<PathBuf>,
    pub enabled: Vec<PathBuf>,
    pub disabled: Vec<PathBuf>,
    pub rounds: usize,
    /// Rounds answered as not testable. They narrowed nothing.
    #[serde(default)]
    pub rounds_not_tested: usize,
    pub confidence: IsolationConfidence,
    pub reduced_confidence: bool,
    pub unrecorded: Vec<PathBuf>,
    #[serde(default)]
    pub unknown: Vec<IsolationUnknownRequirements>,
    pub missing: Vec<IsolationMissingDependency>,
    /// Linked servers the session left alone.
    pub linked_servers: Vec<IsolationLinkedServer>,
    /// Linked servers the session kept in step, as it left them.
    #[serde(default)]
    pub servers: Vec<IsolationServerResult>,
    /// Followed servers whose files could not be reached, so they were not set
    /// to the result. Their safety snapshots keep their starting state.
    #[serde(default)]
    pub unreached: Vec<IsolationUnreachedServer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SearchPhase {
    Subsets,
    Complements,
    Confirmation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SearchState {
    suspects: Vec<PathBuf>,
    granularity: usize,
    phase: SearchPhase,
    group_index: usize,
}

#[derive(Serialize, Deserialize)]
struct IsolationDocument {
    isolation_version: u32,
    #[serde(default)]
    written_by: String,
    #[serde(flatten)]
    session: IsolationSession,
}

impl IsolationDocument {
    fn new(session: IsolationSession) -> Self {
        Self {
            isolation_version: ISOLATION_VERSION,
            written_by: format!(
                "{} {}",
                ephervex_model::APP_NAME,
                ephervex_model::APP_VERSION
            ),
            session,
        }
    }
}

/// Failures specific to the durable isolation workflow.
#[derive(Debug, thiserror::Error)]
pub enum IsolationError {
    #[error("{host} is running")]
    HostRunning {
        /// The name the running host is shown under.
        host: String,
        /// The host to stop before the refused change can go ahead.
        running: InstalledHost,
    },
    #[error("an isolation session already exists for {host}")]
    AlreadyActive { host: String },
    #[error("no isolation session exists for {host}")]
    NotActive { host: String },
    #[error("dependency knowledge must be refreshed before isolation can start")]
    UnrecordedDependencies { paths: Vec<PathBuf> },
    #[error("required dependencies are missing")]
    MissingDependencies {
        dependencies: Vec<IsolationMissingDependency>,
    },
    #[error("what some mods require cannot be known")]
    UnknownRequirements { paths: Vec<PathBuf> },
    #[error("{path} is not a mod this isolation session tests")]
    NotACandidate { path: PathBuf },
    #[error("the current isolation round has already been answered")]
    NotAwaitingAnswer,
    #[error("the mods of {host} no longer match the current isolation round")]
    NotApplied { host: String },
    #[error("the isolation result is not ready to finish")]
    NotFinished,
    #[error("the isolation session has no current round, contradiction, or result")]
    InconsistentState,
    #[error("snapshot {snapshot} is the safety snapshot of an active isolation session")]
    SafetySnapshotInUse { snapshot: SnapshotId },
    #[error("the isolation session belongs to {found}, not {expected}")]
    HostMismatch { expected: String, found: String },
    #[error("{host} already belongs to an isolation session")]
    OwnedElsewhere { host: String },
    #[error("{server} is kept in step by the isolation session of {client}")]
    OwnedByClient { server: String, client: String },
    #[error("{server} is not an installed server linked to this client")]
    ServerNotLinked { server: String },
    #[error("isolation state at {path} could not be read")]
    Unreadable {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("isolation state at {path} could not be written")]
    Unwritable {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("isolation state at {path} is invalid")]
    Invalid {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("isolation state at {path} has version {found}, newer than {supported}")]
    UnsupportedVersion {
        path: PathBuf,
        found: u32,
        supported: u32,
    },
    #[error("the result of an isolation session on {host} cannot become an instance")]
    ResultNeedsInstance { host: String },
    #[error("no instance was made from the isolation result of {host}")]
    ResultInstanceNotCreated {
        host: String,
        #[source]
        source: Box<CoreError>,
    },
    #[error("{instance} was made but is incomplete, and could not be removed")]
    ResultInstanceIncomplete {
        host: String,
        instance: String,
        #[source]
        source: Box<CoreError>,
    },
    #[error("{instance} was made, but {host} was not restored")]
    OriginalNotRestored {
        host: String,
        instance: String,
        #[source]
        source: Box<CoreError>,
    },
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
}

impl IsolationError {
    #[must_use]
    pub const fn message_id(&self) -> &'static str {
        match self {
            Self::HostRunning { .. } => "error-isolation-host-running",
            Self::AlreadyActive { .. } => "error-isolation-already-active",
            Self::NotActive { .. } => "error-isolation-not-active",
            Self::UnrecordedDependencies { .. } => "error-isolation-unrecorded",
            Self::MissingDependencies { .. } => "error-isolation-missing-dependencies",
            Self::UnknownRequirements { .. } => "error-isolation-unknown-requirements",
            Self::NotACandidate { .. } => "error-isolation-not-a-candidate",
            Self::NotAwaitingAnswer => "error-isolation-not-awaiting-answer",
            Self::NotApplied { .. } => "error-isolation-not-applied",
            Self::NotFinished => "error-isolation-not-finished",
            Self::SafetySnapshotInUse { .. } => "error-isolation-snapshot-in-use",
            Self::HostMismatch { .. } => "error-isolation-host-mismatch",
            Self::OwnedElsewhere { .. } => "error-isolation-owned-elsewhere",
            Self::OwnedByClient { .. } => "error-isolation-owned-by-client",
            Self::ServerNotLinked { .. } => "error-isolation-server-not-linked",
            Self::Unreadable { .. } => "error-isolation-unreadable",
            Self::Unwritable { .. } => "error-isolation-unwritable",
            Self::Invalid { .. } | Self::InconsistentState => "error-isolation-invalid",
            Self::UnsupportedVersion { .. } => "error-isolation-version-newer",
            Self::ResultNeedsInstance { .. } => "error-isolation-result-needs-instance",
            Self::ResultInstanceNotCreated { .. } => "error-isolation-result-not-created",
            Self::ResultInstanceIncomplete { .. } => "error-isolation-result-incomplete",
            Self::OriginalNotRestored { .. } => "error-isolation-original-not-restored",
            Self::Snapshot(error) => error.message_id(),
        }
    }

    #[must_use]
    pub fn message_args(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::HostRunning { host, .. }
            | Self::AlreadyActive { host }
            | Self::NotActive { host }
            | Self::OwnedElsewhere { host }
            | Self::ResultNeedsInstance { host }
            | Self::ResultInstanceNotCreated { host, .. }
            | Self::NotApplied { host } => vec![("host", host.clone())],
            Self::ResultInstanceIncomplete { host, instance, .. }
            | Self::OriginalNotRestored { host, instance, .. } => {
                vec![("host", host.clone()), ("instance", instance.clone())]
            }
            Self::ServerNotLinked { server } => vec![("server", server.clone())],
            Self::OwnedByClient { server, client } => {
                vec![("server", server.clone()), ("client", client.clone())]
            }
            Self::SafetySnapshotInUse { snapshot } => {
                vec![("snapshot", snapshot.to_string())]
            }
            Self::UnrecordedDependencies { paths } | Self::UnknownRequirements { paths } => {
                vec![("count", paths.len().to_string())]
            }
            Self::NotACandidate { path } => vec![("path", path.display().to_string())],
            Self::MissingDependencies { dependencies } => {
                vec![("count", dependencies.len().to_string())]
            }
            Self::HostMismatch { expected, found } => {
                vec![("expected", expected.clone()), ("found", found.clone())]
            }
            Self::UnsupportedVersion {
                found, supported, ..
            } => vec![
                ("found", found.to_string()),
                ("supported", supported.to_string()),
            ],
            Self::Snapshot(error) => error.message_args(),
            _ => Vec::new(),
        }
    }

    #[must_use]
    pub fn failing_path(&self) -> Option<PathBuf> {
        match self {
            Self::Unreadable { path, .. }
            | Self::Unwritable { path, .. }
            | Self::Invalid { path, .. }
            | Self::UnsupportedVersion { path, .. } => Some(path.clone()),
            Self::Snapshot(error) => error.failing_path(),
            _ => None,
        }
    }

    /// The failure a two-step operation stopped on, which its own message
    /// does not repeat.
    #[must_use]
    pub fn cause(&self) -> Option<&CoreError> {
        match self {
            Self::ResultInstanceNotCreated { source, .. }
            | Self::ResultInstanceIncomplete { source, .. }
            | Self::OriginalNotRestored { source, .. } => Some(source),
            _ => None,
        }
    }

    /// The running host that refused the change, with the name it is shown
    /// under, so a frontend can offer to stop it and try again.
    #[must_use]
    pub fn running_host(&self) -> Option<(InstalledHost, &str)> {
        match self {
            Self::HostRunning { host, running } => Some((*running, host)),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_cancellation(&self) -> bool {
        matches!(self, Self::Snapshot(error) if error.is_cancellation())
    }
}

impl App {
    /// Plans an isolation session without modifying files or reaching a catalog.
    ///
    /// Requirements come from each jar's own metadata and from what catalogs
    /// recorded. Unrecorded, unknown, and missing requirements are returned for
    /// an explicit decision.
    pub fn plan_isolation(
        &self,
        host: InstalledHost,
        keep: &[PathBuf],
    ) -> CoreResult<IsolationPlan> {
        let graph = ModGraph::build(self, host)?.with_declared_requirements(self, host)?;
        let mut plan = IsolationPlan {
            pinned: keep
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            pinned_closure: Vec::new(),
            candidates: Vec::new(),
            available: Vec::new(),
            initially_enabled: Vec::new(),
            unrecorded: Vec::new(),
            unknown: Vec::new(),
            missing: Vec::new(),
            linked_servers: Vec::new(),
        };
        for path in &plan.pinned {
            let Some(index) = graph.index_of(path) else {
                return Err(CoreError::ModFileMissing { path: path.clone() });
            };
            if graph.entries[index].mod_entry.presence == ModPresence::Missing {
                return Err(CoreError::ModFileMissing { path: path.clone() });
            }
        }
        let mut closures = BTreeMap::new();
        let mut relevant = BTreeSet::new();
        let mut missing = BTreeSet::new();
        let mut titles = DependencyTitles::new(self);
        for (index, entry) in graph.entries.iter().enumerate() {
            let entry = &entry.mod_entry;
            if entry.presence == ModPresence::Missing {
                continue;
            }
            plan.available.push(entry.logical_path.clone());
            if entry.presence == ModPresence::Installed {
                plan.initially_enabled.push(entry.logical_path.clone());
            }
            if entry.presence != ModPresence::Installed
                && !plan.pinned.contains(&entry.logical_path)
            {
                continue;
            }
            let closure = graph.required_closure(index);
            let paths: BTreeSet<_> = closure
                .present
                .iter()
                .map(|entry| entry.logical_path.clone())
                .collect();
            relevant.extend(paths.iter().cloned());
            missing.extend(
                closure
                    .absent
                    .iter()
                    .map(|absent| IsolationMissingDependency {
                        required_by: entry.logical_path.clone(),
                        required_by_name: entry.name.clone(),
                        dependency: titles.of(absent),
                    }),
            );
            if plan.pinned.contains(&entry.logical_path) {
                plan.pinned_closure.extend(paths.iter().cloned());
            }
            closures.insert(entry.logical_path.clone(), (entry.name.clone(), paths));
        }
        plan.pinned_closure.sort();
        plan.pinned_closure.dedup();
        populate_candidates(&mut plan, &closures);
        (plan.unrecorded, plan.unknown) = requirement_gaps(&graph, &relevant);
        plan.available.sort();
        plan.initially_enabled.sort();
        plan.candidates.sort_by(|a, b| a.root.cmp(&b.root));
        plan.missing = missing.into_iter().collect();
        if let InstalledHost::Instance(id) = host {
            let participating = plan.enabled_for(&plan.roots());
            plan.linked_servers = self.linked_server_summaries(&graph, &participating, id)?;
        }
        Ok(plan)
    }

    /// Starts a durable session, captures its safety snapshot, and applies the
    /// first test configuration.
    pub fn begin_isolation(
        &self,
        host: InstalledHost,
        request: IsolationRequest,
        cancel: &CancellationToken,
    ) -> CoreResult<IsolationRound> {
        self.begin_isolation_reporting(
            host,
            request,
            &OperationReporter::silent("operation-starting-isolation"),
            cancel,
        )
    }

    /// Starts a durable session while reporting each meaningful preparation
    /// stage to the caller's existing operation.
    pub fn begin_isolation_reporting(
        &self,
        host: InstalledHost,
        request: IsolationRequest,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<IsolationRound> {
        self.refuse_isolation_while_running(host)?;
        let servers = self.resolve_followed_servers(host, &request.linked_servers)?;
        self.refuse_running_servers(&servers)?;
        // Held until the session file exists, so a mod change either finishes
        // before the safety snapshot is taken or sees the session and is
        // refused. The wait ends if the caller cancels.
        let _gate =
            crate::host_recipe_gate::hold_blocking_for_change(self.registry(), host, cancel)?;
        let _server_gates = servers
            .iter()
            .map(|(id, _)| {
                crate::host_recipe_gate::hold_blocking_for_change(
                    self.registry(),
                    InstalledHost::Server(*id),
                    cancel,
                )
            })
            .collect::<CoreResult<Vec<_>>>()?;
        let path = self.isolation_path(host)?;
        if path.exists() {
            return Err(IsolationError::AlreadyActive {
                host: self.host_display_name(host),
            }
            .into());
        }
        self.refuse_owned_hosts(host, &servers)?;
        let IsolationRequest {
            pinned,
            accept_unrecorded,
            accept_missing,
            accept_unknown,
            linked_servers: _,
        } = request;
        reporter.set_stage(Some("operation-stage-planning-isolation".to_owned()));
        let plan = self.plan_isolation(host, &pinned)?;
        let client_graph = ModGraph::build(self, host)?;
        let participating = plan.enabled_for(&plan.roots());
        let server_plans = servers
            .into_iter()
            .map(|(id, name)| self.plan_isolation_server(&client_graph, &participating, id, name))
            .collect::<CoreResult<Vec<_>>>()?;
        let gaps = require_acknowledged_gaps(
            &plan,
            &server_plans,
            Acknowledged {
                unrecorded: accept_unrecorded,
                missing: accept_missing,
                unknown: accept_unknown,
            },
        )?;
        self.refuse_second_copies(host, &plan)?;
        self.refuse_server_second_copies(&plan, &server_plans)?;
        reporter.set_stage(Some("operation-stage-snapshot-isolation".to_owned()));
        let snapshot = self.create_snapshot(
            host,
            "Before mod isolation",
            SnapshotOrigin::BeforeIsolation,
            cancel,
        )?;
        let followed_servers =
            self.snapshot_followed_servers(host, snapshot.id, server_plans, cancel)?;
        let suspects: Vec<_> = plan
            .candidates
            .iter()
            .map(|candidate| candidate.root.clone())
            .collect();
        let (search, current_round) = first_round(&plan, &suspects);
        let session = IsolationSession {
            host_kind: host.kind().to_owned(),
            host_id: host.id(),
            started_at: Utc::now(),
            safety_snapshot: snapshot.id,
            accepted_unrecorded: gaps.unrecorded,
            accepted_missing: gaps.missing,
            accepted_unknown: gaps.unknown,
            reduced_confidence: gaps.reduce_confidence(),
            suspects,
            granularity: search.granularity,
            history: Vec::new(),
            current_round: Some(current_round.clone()),
            contradiction: None,
            outcome: None,
            followed_servers,
            search,
            plan,
        };
        write_session(&path, &session)?;
        if let Err(error) = self.write_leader_markers(host, &session) {
            self.remove_leader_markers(&session);
            let _ = remove_session(&path);
            self.discard_unused_snapshots(host, session.safety_snapshot, &session.followed_servers);
            return Err(error);
        }
        reporter.set_stage(Some("operation-stage-applying-isolation".to_owned()));
        self.apply_isolation_configuration(host, &session, &current_round.enabled)?;
        Ok(current_round)
    }

    /// Reads a session without changing the host or repairing an interrupted round.
    pub fn isolation_state(&self, host: InstalledHost) -> CoreResult<Option<IsolationSession>> {
        let path = self.isolation_path(host)?;
        let Some(session) = read_session_if_present(&path)? else {
            return Ok(None);
        };
        validate_session_host(host, &session)?;
        Ok(Some(session))
    }

    /// Reapplies the intended configuration after a restart or interrupted batch.
    pub fn resume_isolation(&self, host: InstalledHost) -> CoreResult<IsolationStep> {
        self.refuse_isolation_while_running(host)?;
        let session = self.read_required_session(host)?;
        self.refuse_followed_servers_running(&session)?;
        self.write_leader_markers(host, &session)?;
        self.apply_isolation_configuration(host, &session, session.intended_enabled())?;
        Ok(step_for(&session)?)
    }

    /// Makes the host's mods match the session's intended configuration.
    ///
    /// The session document, not the mods folder, is authoritative. A host
    /// that already matches is left untouched; otherwise the configuration is
    /// reapplied through [`Self::resume_isolation`], which refuses while the
    /// host is running and leaves the session unchanged on failure.
    pub fn reconcile_isolation(&self, host: InstalledHost) -> CoreResult<IsolationReconciliation> {
        let session = self.read_required_session(host)?;
        self.write_leader_markers(host, &session)?;
        if self.isolation_configuration_applied(host, &session)? {
            return Ok(IsolationReconciliation::AlreadyApplied);
        }
        self.resume_isolation(host)?;
        Ok(IsolationReconciliation::Reapplied)
    }

    /// Records an observation and advances deterministic ddmin.
    pub fn answer_isolation_round(
        &self,
        host: InstalledHost,
        answer: RoundAnswer,
    ) -> CoreResult<IsolationStep> {
        self.refuse_isolation_while_running(host)?;
        let path = self.isolation_path(host)?;
        let mut session = self.read_required_session(host)?;
        self.refuse_followed_servers_running(&session)?;
        let round = session
            .current_round
            .clone()
            .ok_or(IsolationError::NotAwaitingAnswer)?;
        // An answer describes the configuration that was tested. If the host
        // no longer has the round's mods, it was not that configuration.
        if !self.isolation_configuration_applied(host, &session)? {
            return Err(IsolationError::NotApplied {
                host: self.host_display_name(host),
            }
            .into());
        }
        let contradiction = contradiction_for(&session.history, &session.search, &round, answer);
        session.history.push(IsolationRoundRecord {
            round: round.clone(),
            answer,
            answered_at: Utc::now(),
            contradiction: contradiction.clone(),
            search_before: session.search.clone(),
        });
        if let Some(contradiction) = contradiction {
            session.current_round = None;
            session.contradiction = Some(contradiction.clone());
            write_session(&path, &session)?;
            return Ok(IsolationStep::Contradiction(contradiction));
        }
        advance_search(&mut session, answer);
        write_session(&path, &session)?;
        self.apply_isolation_configuration(host, &session, session.intended_enabled())?;
        Ok(step_for(&session)?)
    }

    /// Removes one answer, restores that exact round, and reapplies its configuration.
    pub fn undo_isolation_round(&self, host: InstalledHost) -> CoreResult<IsolationRound> {
        self.refuse_isolation_while_running(host)?;
        let path = self.isolation_path(host)?;
        let mut session = self.read_required_session(host)?;
        self.refuse_followed_servers_running(&session)?;
        let record = session
            .history
            .pop()
            .ok_or(IsolationError::NotAwaitingAnswer)?;
        session.search = record.search_before;
        session.suspects = session.search.suspects.clone();
        session.granularity = session.search.granularity;
        session.current_round = Some(record.round.clone());
        session.contradiction = None;
        session.outcome = None;
        // A pin holds for the rest of the session, so a round from before it
        // comes back with the pinned mods enabled.
        if violates_pins(&session.plan, &session.search, &record.round) {
            resettle(&mut session, record.round.index, &record.round.kept);
        }
        write_session(&path, &session)?;
        self.apply_isolation_configuration(host, &session, session.intended_enabled())?;
        session
            .current_round
            .ok_or_else(|| IsolationError::InconsistentState.into())
    }

    /// Enables candidates in the current round only, together with everything
    /// they require, and applies that configuration.
    ///
    /// For a round that cannot start because a mod the round turned off is
    /// needed. The answer then describes the configuration as changed.
    pub fn keep_isolation_mods_this_round(
        &self,
        host: InstalledHost,
        paths: &[PathBuf],
    ) -> CoreResult<IsolationRound> {
        self.refuse_isolation_while_running(host)?;
        let path = self.isolation_path(host)?;
        let mut session = self.read_required_session(host)?;
        self.refuse_followed_servers_running(&session)?;
        let round = session
            .current_round
            .take()
            .ok_or(IsolationError::NotAwaitingAnswer)?;
        require_candidates(&session.plan, paths)?;
        let added = paths
            .iter()
            .filter(|path| !round.enabled_roots.contains(path));
        let kept: Vec<PathBuf> = round.kept.iter().chain(added).cloned().collect();
        let round = with_kept(&session.plan, round, &kept);
        session.current_round = Some(round.clone());
        write_session(&path, &session)?;
        self.apply_isolation_configuration(host, &session, &round.enabled)?;
        Ok(round)
    }

    /// Pins candidates, and everything they require, for the rest of the
    /// session, and applies the round that follows.
    ///
    /// Pinned mods are never tested for removal again and are reported as
    /// pinned. Earlier answers stay as they were given.
    pub fn pin_isolation_mods(
        &self,
        host: InstalledHost,
        paths: &[PathBuf],
    ) -> CoreResult<IsolationStep> {
        self.refuse_isolation_while_running(host)?;
        let path = self.isolation_path(host)?;
        let mut session = self.read_required_session(host)?;
        self.refuse_followed_servers_running(&session)?;
        let round = session
            .current_round
            .take()
            .ok_or(IsolationError::NotAwaitingAnswer)?;
        require_candidates(&session.plan, paths)?;
        pin_candidates(&mut session.plan, paths);
        resettle(&mut session, round.index, &round.kept);
        write_session(&path, &session)?;
        self.apply_isolation_configuration(host, &session, session.intended_enabled())?;
        Ok(step_for(&session)?)
    }

    /// Keeps the smallest tested configuration and its safety snapshot, then
    /// removes the session marker.
    pub fn finish_isolation(&self, host: InstalledHost) -> CoreResult<IsolationReport> {
        self.refuse_isolation_while_running(host)?;
        let path = self.isolation_path(host)?;
        let session = self.read_required_session(host)?;
        self.refuse_followed_servers_running(&session)?;
        let outcome = session.outcome.clone().ok_or(IsolationError::NotFinished)?;
        // One decision about which servers can be reached serves the whole
        // operation, so the report names exactly the ones that were skipped.
        let unreached = self.unreached_servers(&session)?;
        let reached: Vec<&IsolationFollowedServer> = session
            .active_servers()
            .filter(|followed| {
                !unreached
                    .iter()
                    .any(|gone| gone.server == followed.plan.server)
            })
            .collect();
        self.apply_client_isolation_configuration(host, &session, &outcome.enabled)?;
        for followed in &reached {
            self.apply_server_enabled(
                &followed.plan,
                &followed.plan.enabled_for(&outcome.enabled),
            )?;
        }
        // A session from before deletion was refused may have lost its snapshot;
        // the outcome is already applied, so there is nothing left to label.
        let label = format!(
            "Before mod isolation, {}",
            session.started_at.format("%Y-%m-%d")
        );
        let labeled = std::iter::once((host, session.safety_snapshot)).chain(reached.iter().map(
            |followed| {
                (
                    InstalledHost::Server(followed.plan.server),
                    followed.safety_snapshot,
                )
            },
        ));
        for (snapshot_host, snapshot) in labeled {
            match self.rename_snapshot(snapshot_host, snapshot, &label) {
                Ok(_) | Err(SnapshotError::NotFound { .. }) => {}
                Err(error) => return Err(error.into()),
            }
        }
        let mut report = report_for(&session, &outcome);
        report
            .servers
            .retain(|server| !unreached.iter().any(|gone| gone.server == server.server));
        report.unreached = unreached;
        remove_session(&path)?;
        self.remove_leader_markers(&session);
        Ok(report)
    }

    /// Restores the exact pre-isolation snapshot and removes the session marker.
    pub fn cancel_isolation(
        &self,
        host: InstalledHost,
        cancel: &CancellationToken,
    ) -> CoreResult<IsolationCancel> {
        self.refuse_isolation_while_running(host)?;
        let path = self.isolation_path(host)?;
        let mut session = self.read_required_session(host)?;
        self.refuse_followed_servers_running(&session)?;
        let mut warnings = Vec::new();
        let mut server_warnings = Vec::new();
        let unreached = self.unreached_servers(&session)?;
        // Each server is marked released as soon as it is restored, so a cancel that
        // fails later does not restore it again over what it has run since.
        for index in 0..session.followed_servers.len() {
            let followed = &session.followed_servers[index];
            // A server judged out of reach has nothing to restore now.
            if followed.is_released()
                || unreached
                    .iter()
                    .any(|gone| gone.server == followed.plan.server)
            {
                continue;
            }
            let server_host = InstalledHost::Server(followed.plan.server);
            match self.restore_isolation_snapshot(server_host, followed.safety_snapshot, cancel) {
                Ok(restore) => {
                    warnings.extend(restore.warnings);
                    server_warnings.extend(restore.server_warnings);
                }
                Err(SnapshotError::NotFound { .. }) => {
                    self.apply_server_enabled(&followed.plan, &followed.plan.initially_enabled())?;
                }
                Err(error) => return Err(error.into()),
            }
            session.followed_servers[index].mark_released();
            write_session(&path, &session)?;
        }
        match self.restore_isolation_snapshot(host, session.safety_snapshot, cancel) {
            Ok(restore) => {
                warnings.extend(restore.warnings);
                server_warnings.extend(restore.server_warnings);
            }
            // The snapshot was deleted before deletion was refused. Re-enabling
            // the recorded starting mods is the closest remaining restore.
            Err(SnapshotError::NotFound { .. }) => {
                self.apply_client_isolation_configuration(
                    host,
                    &session,
                    &session.plan.initially_enabled,
                )?;
            }
            Err(error) => return Err(error.into()),
        }
        remove_session(&path)?;
        self.remove_leader_markers(&session);
        Ok(IsolationCancel {
            warnings,
            server_warnings,
            unreached,
        })
    }

    /// Makes a new instance of the isolation result, then restores the
    /// original instance and ends the session.
    ///
    /// The new instance is a copy of the original taken with the result applied,
    /// so it keeps the exact Minecraft version, loader, and configuration the
    /// result was tested with. The mods the session turned off are removed from
    /// the copy, so its mods are exactly the result's enabled ones. Nothing is
    /// upgraded or substituted.
    ///
    /// Two steps can fail, and each leaves a state the error names. When the copy
    /// cannot be made, nothing was created and the session still waits at its
    /// result, except when the copy could not be cleaned up and could not be
    /// removed either: the error then names the incomplete instance left behind. When the copy was made but the original cannot be restored, the
    /// new instance stands and the session stays active; canceling it retries
    /// the restore. Linked servers are restored with the original, as when a
    /// session is canceled.
    pub fn split_isolation_result(
        &self,
        host: InstalledHost,
        name: Option<&str>,
        cancel: &CancellationToken,
    ) -> CoreResult<IsolationSplit> {
        let InstalledHost::Instance(source) = host else {
            return Err(IsolationError::ResultNeedsInstance {
                host: self.host_display_name(host),
            }
            .into());
        };
        self.refuse_isolation_while_running(host)?;
        let session = self.read_required_session(host)?;
        self.refuse_followed_servers_running(&session)?;
        let outcome = session.outcome.clone().ok_or(IsolationError::NotFinished)?;
        let host_name = self.host_display_name(host);
        if cancel.is_cancelled() {
            return Err(SnapshotError::Canceled.into());
        }
        let instance = self
            .copy_isolation_result(source, &host_name, &session, &outcome, name)
            .map_err(|error| match error {
                incomplete @ CoreError::Isolation(IsolationError::ResultInstanceIncomplete {
                    ..
                }) => incomplete,
                other => IsolationError::ResultInstanceNotCreated {
                    host: host_name.clone(),
                    source: Box::new(other),
                }
                .into(),
            })?;
        match self.cancel_isolation(host, cancel) {
            Ok(restore) => Ok(IsolationSplit { instance, restore }),
            Err(source) => Err(IsolationError::OriginalNotRestored {
                host: host_name,
                instance: instance.name,
                source: Box::new(source),
            }
            .into()),
        }
    }

    /// Copies the host as it stands with the result applied, and removes the
    /// mods the session turned off from the copy.
    fn copy_isolation_result(
        &self,
        source: InstanceId,
        host_name: &str,
        session: &IsolationSession,
        outcome: &IsolationOutcome,
        name: Option<&str>,
    ) -> CoreResult<ClientRecord> {
        self.apply_client_isolation_configuration(
            InstalledHost::Instance(source),
            session,
            &outcome.enabled,
        )?;
        let name = match name {
            Some(name) => name.to_owned(),
            None => crate::name_with_suffix(
                &self.current_client(source)?.name,
                RESULT_INSTANCE_NAME_SUFFIX,
            ),
        };
        let copy =
            self.duplicate_client(source, &DuplicateClient::named(name), AbsentModPolicy::Keep)?;
        if let Err(error) = remove_turned_off_mods(&copy.record, &outcome.disabled) {
            // A copy that still holds what the result left out is not the result.
            return match self.delete_client(copy.record.id, FileDisposition::Remove) {
                Ok(_) => Err(error),
                Err(removal) => {
                    tracing::warn!(%removal, instance = %copy.record.id, "an incomplete copy of an isolation result could not be removed");
                    Err(IsolationError::ResultInstanceIncomplete {
                        host: host_name.to_owned(),
                        instance: copy.record.name,
                        source: Box::new(error),
                    }
                    .into())
                }
            };
        }
        Ok(copy.record)
    }

    /// Reads the session an operation acts on, releasing the servers deleted
    /// behind it so they never keep it from ending.
    fn read_required_session(&self, host: InstalledHost) -> CoreResult<IsolationSession> {
        let path = self.isolation_path(host)?;
        let mut session =
            read_session_if_present(&path)?.ok_or_else(|| IsolationError::NotActive {
                host: self.host_display_name(host),
            })?;
        validate_session_host(host, &session)?;
        let mut released = false;
        for followed in &mut session.followed_servers {
            if !followed.is_released() && !self.server_exists(followed.plan.server)? {
                followed.mark_released();
                released = true;
            }
        }
        if released {
            write_session(&path, &session)?;
        }
        Ok(session)
    }

    fn isolation_path(&self, host: InstalledHost) -> CoreResult<PathBuf> {
        Ok(
            ephervex_storage::metadata::metadata_dir(&self.host_layout(host)?.root)
                .join(ephervex_storage::metadata::ISOLATION_FILE),
        )
    }

    /// Refuses while any of the servers a session would keep in step may be running.
    fn refuse_running_servers(&self, servers: &[(ServerId, String)]) -> CoreResult<()> {
        for (id, name) in servers {
            if self.host_is_running(InstalledHost::Server(*id))? {
                return Err(IsolationError::HostRunning {
                    host: name.clone(),
                    running: InstalledHost::Server(*id),
                }
                .into());
            }
        }
        Ok(())
    }

    fn refuse_isolation_while_running(&self, host: InstalledHost) -> CoreResult<()> {
        if self.host_is_running(host)? {
            Err(IsolationError::HostRunning {
                host: self.host_display_name(host),
                running: host,
            }
            .into())
        } else {
            Ok(())
        }
    }

    /// Refuses a session that would turn on a jar declaring the mod id of
    /// another jar loading beside it, since the game would not start and the
    /// failure would be blamed on whatever the round tests.
    ///
    /// Every jar in a closure of the plan loads in some round, and the
    /// confirmation round loads them all. Two jars the host already loaded
    /// together are its own state, so only the ones it would turn on are checked.
    fn refuse_second_copies(&self, host: InstalledHost, plan: &IsolationPlan) -> CoreResult<()> {
        let turned_on: BTreeSet<&PathBuf> = plan
            .pinned_closure
            .iter()
            .chain(
                plan.candidates
                    .iter()
                    .flat_map(|candidate| &candidate.closure),
            )
            .filter(|path| !plan.initially_enabled.contains(path))
            .collect();
        self.require_distinct_jars(host, turned_on)
    }

    /// Refuses turning on jars that declare the mod id of another jar loading
    /// beside them.
    pub(crate) fn require_distinct_jars(
        &self,
        host: InstalledHost,
        turned_on: BTreeSet<&PathBuf>,
    ) -> CoreResult<()> {
        if turned_on.is_empty() {
            return Ok(());
        }
        let layout = self.host_layout(host)?;
        let jars: Vec<(&Path, PathBuf)> = turned_on
            .into_iter()
            .map(|path| {
                let jar = layout.game_dir.join(ephervex_pack::disabled_path(path));
                (path.as_path(), jar)
            })
            .collect();
        let jars: Vec<(&Path, &Path)> = jars
            .iter()
            .map(|(path, jar)| (*path, jar.as_path()))
            .collect();
        ephervex_pack::require_distinct_mod_id(layout.recipe.as_ref(), &layout.game_dir, &jars)?;
        Ok(())
    }

    /// Whether every mod the session manages is enabled exactly when intended,
    /// on the host and on each server that follows it.
    fn isolation_configuration_applied(
        &self,
        host: InstalledHost,
        session: &IsolationSession,
    ) -> CoreResult<bool> {
        let graph = ModGraph::build(self, host)?;
        let intended: BTreeSet<_> = session.intended_enabled().iter().collect();
        let client_applied = session.plan.available.iter().all(|path| {
            graph.index_of(path).is_some_and(|index| {
                match graph.entries[index].mod_entry.presence {
                    ModPresence::Installed => intended.contains(path),
                    ModPresence::Disabled => !intended.contains(path),
                    ModPresence::Missing => false,
                }
            })
        });
        if !client_applied {
            return Ok(false);
        }
        self.server_configurations_applied(session, session.intended_enabled())
    }

    /// Applies a configuration to the host and to each server that follows it.
    fn apply_isolation_configuration(
        &self,
        host: InstalledHost,
        session: &IsolationSession,
        enabled: &[PathBuf],
    ) -> CoreResult<()> {
        self.apply_client_isolation_configuration(host, session, enabled)?;
        self.apply_server_configurations(session, enabled)
    }

    fn apply_client_isolation_configuration(
        &self,
        host: InstalledHost,
        session: &IsolationSession,
        enabled: &[PathBuf],
    ) -> CoreResult<()> {
        let enabled: BTreeSet<_> = enabled.iter().collect();
        let changes: Vec<_> = session
            .plan
            .available
            .iter()
            .map(|path| (path.clone(), enabled.contains(path)))
            .collect();
        self.apply_mod_toggles(host, &changes, SecondCopies::Tolerated)?;
        Ok(())
    }
}

/// Deletes the jars the session turned off from the copy, then forgets the
/// records of mods the copy no longer has.
fn remove_turned_off_mods(copy: &ClientRecord, disabled: &[PathBuf]) -> CoreResult<()> {
    let game_dir = ephervex_storage::metadata::client_game_dir(&copy.root);
    for path in disabled {
        // The session document is read back from disk, so a path in it is
        // checked before it is joined onto the copy's game directory.
        if !path
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
        {
            return Err(IsolationError::NotACandidate { path: path.clone() }.into());
        }
        let jar = game_dir.join(ephervex_pack::disabled_path(path));
        match std::fs::remove_file(&jar) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(ephervex_storage::RegistryError::Io { path: jar, source }.into());
            }
        }
    }
    crate::instance::forget_absent_mods(&copy.root);
    Ok(())
}

/// Names for required projects no jar here provides, from the catalog titles
/// Ephervex remembers. Read on first use, since most plans need none.
pub(crate) struct DependencyTitles {
    cache: ephervex_download::CacheLayout,
    remembered: Option<Vec<crate::mod_display_cache::RememberedDisplay>>,
}

impl DependencyTitles {
    pub(crate) fn new(app: &App) -> Self {
        Self {
            cache: ephervex_download::CacheLayout::new(app.paths().cache_dir()),
            remembered: None,
        }
    }

    /// The remembered title of `absent`'s project, else the name it carries.
    pub(crate) fn of(&mut self, absent: &crate::dependencies::ImpactedMod) -> String {
        let Some(project) = absent.project_id.as_deref() else {
            return absent.name.clone();
        };
        let cache = &self.cache;
        self.remembered
            .get_or_insert_with(|| {
                [
                    ephervex_model::ModProvider::Modrinth,
                    ephervex_model::ModProvider::CurseForge,
                ]
                .into_iter()
                .map(|provider| crate::mod_display_cache::read(cache, provider.as_str()))
                .collect()
            })
            .iter()
            .find_map(|remembered| remembered.compose(project, None))
            .map_or_else(|| absent.name.clone(), |display| display.title)
    }
}

/// The acknowledgements a start was given.
#[derive(Debug, Clone, Copy)]
struct Acknowledged {
    unrecorded: bool,
    missing: bool,
    unknown: bool,
}

/// What the acknowledgements a start was given cover.
struct AcceptedGaps {
    unrecorded: bool,
    missing: bool,
    unknown: bool,
}

impl AcceptedGaps {
    /// Whether any acknowledged gap leaves the result unproven.
    const fn reduce_confidence(&self) -> bool {
        self.unrecorded || self.missing || self.unknown
    }
}

/// The mods in `relevant` whose requirements are unrecorded, and those whose
/// requirements cannot be known.
pub(crate) fn requirement_gaps(
    graph: &ModGraph,
    relevant: &BTreeSet<PathBuf>,
) -> (Vec<PathBuf>, Vec<IsolationUnknownRequirements>) {
    let mut unrecorded = Vec::new();
    let mut unknown = Vec::new();
    for (index, entry) in graph.entries.iter().enumerate() {
        let entry = &entry.mod_entry;
        if !relevant.contains(&entry.logical_path) {
            continue;
        }
        match graph.requirement_knowledge(index) {
            RequirementKnowledge::Known => {}
            RequirementKnowledge::Unrecorded => unrecorded.push(entry.logical_path.clone()),
            RequirementKnowledge::Unknown { unprovided } => {
                unknown.push(IsolationUnknownRequirements {
                    path: entry.logical_path.clone(),
                    name: entry.name.clone(),
                    unprovided,
                });
            }
        }
    }
    unrecorded.sort();
    unknown.sort();
    (unrecorded, unknown)
}

/// Refuses a start whose host or named servers have dependency gaps that
/// were not acknowledged.
fn require_acknowledged_gaps(
    plan: &IsolationPlan,
    servers: &[IsolationServerPlan],
    acknowledged: Acknowledged,
) -> Result<AcceptedGaps, IsolationError> {
    let missing: Vec<_> = plan
        .missing
        .iter()
        .chain(servers.iter().flat_map(|server| &server.missing))
        .cloned()
        .collect();
    let unrecorded: Vec<_> = plan
        .unrecorded
        .iter()
        .chain(servers.iter().flat_map(|server| &server.unrecorded))
        .cloned()
        .collect();
    let unknown: Vec<_> = plan
        .unknown
        .iter()
        .chain(servers.iter().flat_map(|server| &server.unknown))
        .map(|unknown| unknown.path.clone())
        .collect();
    if !acknowledged.missing && !missing.is_empty() {
        return Err(IsolationError::MissingDependencies {
            dependencies: missing,
        });
    }
    if !acknowledged.unrecorded && !unrecorded.is_empty() {
        return Err(IsolationError::UnrecordedDependencies { paths: unrecorded });
    }
    if !acknowledged.unknown && !unknown.is_empty() {
        return Err(IsolationError::UnknownRequirements { paths: unknown });
    }
    let unrecorded = acknowledged.unrecorded && !unrecorded.is_empty();
    let missing = acknowledged.missing && !missing.is_empty();
    let unknown = acknowledged.unknown && !unknown.is_empty();
    Ok(AcceptedGaps {
        unrecorded,
        missing,
        unknown,
    })
}

/// Refuses a path that is not a candidate of the plan.
fn require_candidates(plan: &IsolationPlan, paths: &[PathBuf]) -> Result<(), IsolationError> {
    match paths.iter().find(|path| {
        !plan
            .candidates
            .iter()
            .any(|candidate| &candidate.root == *path)
    }) {
        Some(path) => Err(IsolationError::NotACandidate { path: path.clone() }),
        None => Ok(()),
    }
}

/// The search state and first round of a session over `suspects`.
fn first_round(plan: &IsolationPlan, suspects: &[PathBuf]) -> (SearchState, IsolationRound) {
    let confirmation = SearchState {
        suspects: suspects.to_vec(),
        granularity: suspects.len().max(1),
        phase: SearchPhase::Confirmation,
        group_index: 0,
    };
    let mut search = SearchState {
        suspects: suspects.to_vec(),
        granularity: 2,
        phase: SearchPhase::Subsets,
        group_index: 0,
    };
    // Two or more candidates always leave a smaller dependency-closed set
    // to test, so settling only falls back to confirmation for zero or one.
    let round = match (suspects.len() > 1).then(|| settle(plan, &[], &mut search, 1)) {
        Some(Settled::Round(round)) => round,
        Some(Settled::Complete(_)) | None => {
            search = confirmation;
            round_for(plan, &search, 1)
        }
    };
    (search, round)
}

fn step_for(session: &IsolationSession) -> Result<IsolationStep, IsolationError> {
    if let Some(contradiction) = &session.contradiction {
        Ok(IsolationStep::Contradiction(contradiction.clone()))
    } else if let Some(outcome) = &session.outcome {
        Ok(IsolationStep::Complete(outcome.clone()))
    } else if let Some(round) = &session.current_round {
        Ok(IsolationStep::AwaitingAnswer(round.clone()))
    } else {
        Err(IsolationError::InconsistentState)
    }
}

fn advance_search(session: &mut IsolationSession, answer: RoundAnswer) {
    let current = session.current_round.take();
    let Some(current) = current else {
        return;
    };
    let next_index = current.index.saturating_add(1);
    if session.search.phase == SearchPhase::Confirmation {
        if answer == RoundAnswer::Reproduced {
            // The outcome is the configuration that was tested, including
            // candidates kept for this round.
            session.search.suspects = current.enabled_roots;
            complete_search(session, IsolationConfidence::SmallestReached);
        } else if answer == RoundAnswer::CouldNotTest {
            // Nothing was learned, and there is no other configuration to try,
            // so the same one is asked again once the user can test it.
            session.current_round = Some(IsolationRound {
                index: next_index,
                ..current
            });
        } else {
            // There is no smaller candidate configuration to try. Keeping the
            // round current would invite repeated answers to the same facts;
            // the recorded non-reproduction remains undoable, but cannot be
            // presented as a successful result.
            session.contradiction = Some(RoundContradiction {
                reproducing_round: None,
                conflicting_round: current.index,
            });
        }
        return;
    }

    if answer == RoundAnswer::Reproduced {
        let next_granularity = if current.kind == IsolationRoundKind::Complement {
            session.search.granularity.saturating_sub(1).max(2)
        } else {
            2
        };
        // A round's roots are dependency-closed, so the reproducing set keeps
        // every candidate it actually enabled rather than only the ones chosen.
        session.search.suspects = current.enabled_roots;
        session.suspects = session.search.suspects.clone();
        if session.search.suspects.len() <= 1 {
            complete_search(session, IsolationConfidence::SmallestReached);
            return;
        }
        session.search.granularity = next_granularity.min(session.search.suspects.len());
        session.search.phase = SearchPhase::Subsets;
        session.search.group_index = 0;
    } else if !move_past_non_reproducing(&mut session.search) {
        complete_search(session, IsolationConfidence::OneMinimal);
        return;
    }
    match settle(
        &session.plan,
        &session.history,
        &mut session.search,
        next_index,
    ) {
        Settled::Round(round) => {
            session.suspects = session.search.suspects.clone();
            session.granularity = session.search.granularity;
            session.current_round = Some(round);
        }
        Settled::Complete(confidence) => complete_search(session, confidence),
    }
}

/// Moves to the next ddmin configuration after one that did not reproduce.
/// Returns `false` once every complement at full granularity is exhausted.
fn move_past_non_reproducing(search: &mut SearchState) -> bool {
    let group_count = split_groups(&search.suspects, search.granularity).len();
    if search.group_index + 1 < group_count {
        search.group_index += 1;
    } else if search.phase == SearchPhase::Subsets {
        search.phase = SearchPhase::Complements;
        search.group_index = 0;
    } else if search.granularity < search.suspects.len() {
        search.granularity = (search.granularity * 2).min(search.suspects.len());
        search.phase = SearchPhase::Subsets;
        search.group_index = 0;
    } else {
        return false;
    }
    true
}

enum Settled {
    Round(IsolationRound),
    Complete(IsolationConfidence),
}

/// Advances past configurations whose answer is already known, so the user
/// is only asked about one that can narrow the search.
fn settle(
    plan: &IsolationPlan,
    history: &[IsolationRoundRecord],
    search: &mut SearchState,
    index: u32,
) -> Settled {
    loop {
        let round = round_for(plan, search, index);
        if round_is_informative(search, history, &round) {
            return Settled::Round(round);
        }
        if !move_past_non_reproducing(search) {
            return Settled::Complete(IsolationConfidence::OneMinimal);
        }
    }
}

/// A round is skipped, and treated as not reproducing, when it would enable no
/// candidate (ddmin's usual assumption), every current suspect (no progress),
/// or only files an earlier non-reproducing round already enabled.
fn round_is_informative(
    search: &SearchState,
    history: &[IsolationRoundRecord],
    round: &IsolationRound,
) -> bool {
    if search.phase == SearchPhase::Confirmation {
        return true;
    }
    if round.enabled_roots.is_empty() || round.enabled_roots.len() >= search.suspects.len() {
        return false;
    }
    let enabled: BTreeSet<_> = round.enabled.iter().collect();
    !history.iter().any(|record| {
        record.answer == RoundAnswer::DidNotReproduce
            && enabled.is_subset(&record.round.enabled.iter().collect())
    })
}

fn complete_search(session: &mut IsolationSession, confidence: IsolationConfidence) {
    // A configuration that could not be tested proved nothing, so removing a
    // remaining candidate is not known to stop the issue.
    let untested = session
        .history
        .iter()
        .any(|record| record.answer == RoundAnswer::CouldNotTest);
    let confidence = if untested {
        IsolationConfidence::SmallestReached
    } else {
        confidence
    };
    let roots = session.search.suspects.clone();
    let enabled = session.plan.enabled_for(&roots);
    let enabled_set: BTreeSet<_> = enabled.iter().collect();
    let disabled = session
        .plan
        .available
        .iter()
        .filter(|path| !enabled_set.contains(path))
        .cloned()
        .collect();
    session.suspects.clone_from(&roots);
    session.granularity = session.search.granularity;
    session.current_round = None;
    session.outcome = Some(IsolationOutcome {
        roots,
        enabled,
        disabled,
        confidence,
    });
}

fn round_for(plan: &IsolationPlan, search: &SearchState, index: u32) -> IsolationRound {
    let groups = split_groups(&search.suspects, search.granularity);
    let group = groups.get(search.group_index).cloned().unwrap_or_default();
    // Both kinds of round stay closed under required dependencies: a subset
    // brings in the suspects its group requires, and a complement also drops
    // every suspect requiring something in the removed group.
    let roots = match search.phase {
        SearchPhase::Confirmation => search.suspects.clone(),
        SearchPhase::Subsets => plan.required_by(&search.suspects, &group),
        SearchPhase::Complements => plan.without_dependents(&search.suspects, &group),
    };
    let enabled = plan.enabled_for(&roots);
    let enabled_set: BTreeSet<_> = enabled.iter().collect();
    let disabled = plan
        .available
        .iter()
        .filter(|path| !enabled_set.contains(path))
        .cloned()
        .collect();
    IsolationRound {
        index,
        kind: match search.phase {
            SearchPhase::Subsets => IsolationRoundKind::Subset,
            SearchPhase::Complements => IsolationRoundKind::Complement,
            SearchPhase::Confirmation => IsolationRoundKind::Confirmation,
        },
        granularity: search.granularity,
        group_index: search.group_index,
        group_count: groups.len().max(1),
        enabled_roots: roots,
        enabled,
        disabled,
        kept: Vec::new(),
    }
}

/// `round` with the candidates in `kept`, and every candidate they require,
/// enabled as well.
fn with_kept(plan: &IsolationPlan, mut round: IsolationRound, kept: &[PathBuf]) -> IsolationRound {
    let closures = plan.closures();
    let mut roots: BTreeSet<PathBuf> = round.enabled_roots.iter().cloned().collect();
    for root in kept {
        let Some(closure) = closures.get(root.as_path()) else {
            continue;
        };
        roots.extend(
            plan.candidates
                .iter()
                .filter(|candidate| closure.contains(candidate.root.as_path()))
                .map(|candidate| candidate.root.clone()),
        );
    }
    let mut kept: Vec<PathBuf> = kept
        .iter()
        .filter(|root| closures.contains_key(root.as_path()))
        .cloned()
        .collect();
    kept.sort();
    kept.dedup();
    round.enabled_roots = roots.into_iter().collect();
    round.enabled = plan.enabled_for(&round.enabled_roots);
    let enabled: BTreeSet<_> = round.enabled.iter().collect();
    round.disabled = plan
        .available
        .iter()
        .filter(|path| !enabled.contains(path))
        .cloned()
        .collect();
    round.kept = kept;
    round
}

/// Pins `roots`, and everything they require, for the rest of the session.
/// They stop being candidates.
fn pin_candidates(plan: &mut IsolationPlan, roots: &[PathBuf]) {
    let closures: BTreeMap<PathBuf, Vec<PathBuf>> = plan
        .candidates
        .iter()
        .map(|candidate| (candidate.root.clone(), candidate.closure.clone()))
        .collect();
    for root in roots {
        if let Some(closure) = closures.get(root) {
            plan.pinned.push(root.clone());
            plan.pinned_closure.extend(closure.iter().cloned());
        }
    }
    plan.pinned.sort();
    plan.pinned.dedup();
    plan.pinned_closure.sort();
    plan.pinned_closure.dedup();
    let pinned: BTreeSet<&PathBuf> = plan.pinned_closure.iter().collect();
    plan.candidates
        .retain(|candidate| !pinned.contains(&candidate.root));
}

/// Whether the search state or `round` still treats something pinned as a
/// candidate, or leaves something pinned disabled.
fn violates_pins(plan: &IsolationPlan, search: &SearchState, round: &IsolationRound) -> bool {
    let enabled: BTreeSet<&PathBuf> = round.enabled.iter().collect();
    search
        .suspects
        .iter()
        .chain(&round.enabled_roots)
        .any(|root| plan.pinned_closure.contains(root))
        || plan
            .pinned_closure
            .iter()
            .any(|path| !enabled.contains(path))
}

/// Recomputes the round at `index` after the pins changed: pinned mods leave
/// the suspects, and the current pass starts again over the rest.
///
/// Removing suspects regroups them, so a position in the old grouping names a
/// different group in the new one. Starting the pass over asks every
/// configuration of the new grouping that history does not already answer.
/// Candidates kept for this round stay kept.
fn resettle(session: &mut IsolationSession, index: u32, kept: &[PathBuf]) {
    let pinned: BTreeSet<PathBuf> = session.plan.pinned_closure.iter().cloned().collect();
    let search = &mut session.search;
    search.suspects.retain(|root| !pinned.contains(root));
    let kept: Vec<PathBuf> = kept
        .iter()
        .filter(|root| !pinned.contains(*root))
        .cloned()
        .collect();
    let settled = if search.suspects.len() <= 1 {
        search.granularity = search.suspects.len().max(1);
        search.phase = SearchPhase::Confirmation;
        search.group_index = 0;
        Settled::Round(round_for(&session.plan, search, index))
    } else {
        if search.phase == SearchPhase::Confirmation {
            search.granularity = 2;
        }
        search.phase = SearchPhase::Subsets;
        search.granularity = search.granularity.clamp(2, search.suspects.len());
        search.group_index = 0;
        settle(&session.plan, &session.history, search, index)
    };
    session.suspects = session.search.suspects.clone();
    session.granularity = session.search.granularity;
    match settled {
        Settled::Round(round) => {
            session.current_round = Some(with_kept(&session.plan, round, &kept));
        }
        Settled::Complete(confidence) => complete_search(session, confidence),
    }
}

fn split_groups(items: &[PathBuf], granularity: usize) -> Vec<Vec<PathBuf>> {
    if items.is_empty() {
        return vec![Vec::new()];
    }
    let count = granularity.clamp(1, items.len());
    let base = items.len() / count;
    let remainder = items.len() % count;
    let mut groups = Vec::with_capacity(count);
    let mut start = 0;
    for index in 0..count {
        let length = base + usize::from(index < remainder);
        groups.push(items[start..start + length].to_vec());
        start += length;
    }
    groups
}

/// The earlier observation an answer cannot be reconciled with, if any.
///
/// The suspects always reproduce, so outside confirmation (which treats this
/// case itself) a round enabling every suspect, possibly with mods kept for
/// it, cannot fail to reproduce either. Round 0 stands for that premise.
fn contradiction_for(
    history: &[IsolationRoundRecord],
    search: &SearchState,
    current: &IsolationRound,
    answer: RoundAnswer,
) -> Option<RoundContradiction> {
    if answer != RoundAnswer::DidNotReproduce {
        return None;
    }
    let conflicting_round = current.index;
    if search.phase != SearchPhase::Confirmation
        && !search.suspects.is_empty()
        && search
            .suspects
            .iter()
            .all(|suspect| current.enabled_roots.contains(suspect))
    {
        return Some(RoundContradiction {
            reproducing_round: None,
            conflicting_round,
        });
    }
    let current: BTreeSet<_> = current.enabled.iter().collect();
    history.iter().find_map(|record| {
        if record.answer != RoundAnswer::Reproduced {
            return None;
        }
        let reproduced: BTreeSet<_> = record.round.enabled.iter().collect();
        reproduced
            .is_subset(&current)
            .then_some(RoundContradiction {
                reproducing_round: Some(record.round.index),
                conflicting_round,
            })
    })
}

fn report_for(session: &IsolationSession, outcome: &IsolationOutcome) -> IsolationReport {
    let roots: BTreeSet<_> = outcome.roots.iter().collect();
    let outermost: BTreeSet<_> = session.plan.outermost(&outcome.roots).into_iter().collect();
    let remaining_candidates = session
        .plan
        .candidates
        .iter()
        .filter(|candidate| outermost.contains(&candidate.root))
        .map(|candidate| IsolationResultCandidate {
            root: candidate.root.clone(),
            name: candidate.name.clone(),
            closure: candidate.closure.clone(),
        })
        .collect();
    let pinned: BTreeSet<_> = session.plan.pinned.iter().collect();
    let pinned_closure: BTreeSet<_> = session.plan.pinned_closure.iter().collect();
    let pinned_dependencies = session
        .plan
        .pinned_closure
        .iter()
        .filter(|path| !pinned.contains(path))
        .cloned()
        .collect();
    let required_dependencies = outcome
        .enabled
        .iter()
        .filter(|path| !outermost.contains(*path) && !pinned_closure.contains(path))
        .cloned()
        .collect();
    let excluded_roots = session
        .plan
        .candidates
        .iter()
        .filter(|candidate| !roots.contains(&candidate.root))
        .map(|candidate| candidate.root.clone())
        .collect();
    IsolationReport {
        safety_snapshot: session.safety_snapshot,
        remaining_candidates,
        pinned: session.plan.pinned.clone(),
        pinned_dependencies,
        required_dependencies,
        excluded_roots,
        enabled: outcome.enabled.clone(),
        disabled: outcome.disabled.clone(),
        rounds: session.history.len(),
        rounds_not_tested: session
            .history
            .iter()
            .filter(|record| record.answer == RoundAnswer::CouldNotTest)
            .count(),
        confidence: outcome.confidence,
        reduced_confidence: session.confidence_is_reduced(),
        unrecorded: session.plan.unrecorded.clone(),
        unknown: session.plan.unknown.clone(),
        missing: session.plan.missing.clone(),
        linked_servers: session
            .unchanged_linked_servers()
            .into_iter()
            .cloned()
            .collect(),
        servers: session
            .active_servers()
            .map(|followed| {
                let enabled = followed.plan.enabled_for(&outcome.enabled);
                IsolationServerResult {
                    server: followed.plan.server,
                    name: followed.plan.name.clone(),
                    safety_snapshot: followed.safety_snapshot,
                    disabled: followed.plan.disabled_for(&enabled),
                    enabled,
                    untested: followed.plan.untested(),
                }
            })
            .collect(),
        unreached: Vec::new(),
    }
}

/// Reads the session of the host rooted at `root`, without reading the host's
/// recipe.
pub(crate) fn read_session_at(
    root: &Path,
    host: InstalledHost,
) -> Result<Option<IsolationSession>, IsolationError> {
    let path = ephervex_storage::metadata::metadata_dir(root)
        .join(ephervex_storage::metadata::ISOLATION_FILE);
    let Some(session) = read_session_if_present(&path)? else {
        return Ok(None);
    };
    validate_session_host(host, &session)?;
    Ok(Some(session))
}

fn validate_session_host(
    host: InstalledHost,
    session: &IsolationSession,
) -> Result<(), IsolationError> {
    let expected = format!("{}:{}", host.kind(), host.id());
    let found = format!("{}:{}", session.host_kind, session.host_id);
    if session.host_kind == host.kind() && session.host_id == host.id() {
        Ok(())
    } else {
        Err(IsolationError::HostMismatch { expected, found })
    }
}

fn write_session(path: &Path, session: &IsolationSession) -> Result<(), IsolationError> {
    ephervex_storage::write_atomic(
        path,
        ephervex_storage::AtomicWriteOptions::private(),
        |file| {
            serde_json::to_writer(file, &IsolationDocument::new(session.clone()))
                .map_err(std::io::Error::other)
        },
    )
    .map_err(|source| IsolationError::Unwritable {
        path: path.to_path_buf(),
        source,
    })
}

fn read_session_if_present(path: &Path) -> Result<Option<IsolationSession>, IsolationError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(IsolationError::Unreadable {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let document: IsolationDocument =
        serde_json::from_slice(&bytes).map_err(|source| IsolationError::Invalid {
            path: path.to_path_buf(),
            source,
        })?;
    if document.isolation_version > ISOLATION_VERSION {
        return Err(IsolationError::UnsupportedVersion {
            path: path.to_path_buf(),
            found: document.isolation_version,
            supported: ISOLATION_VERSION,
        });
    }
    validate_session_shape(path, &document.session)?;
    Ok(Some(document.session))
}

fn validate_session_shape(path: &Path, session: &IsolationSession) -> Result<(), IsolationError> {
    let terminal_states = usize::from(session.current_round.is_some())
        + usize::from(session.contradiction.is_some())
        + usize::from(session.outcome.is_some());
    if terminal_states == 1 {
        return Ok(());
    }
    Err(IsolationError::Invalid {
        path: path.to_path_buf(),
        source: serde_json::Error::io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "expected exactly one current round, contradiction, or outcome",
        )),
    })
}

fn remove_session(path: &Path) -> Result<(), IsolationError> {
    std::fs::remove_file(path).map_err(|source| IsolationError::Unwritable {
        path: path.to_path_buf(),
        source,
    })?;
    ephervex_storage::sync_parent(path).map_err(|source| IsolationError::Unwritable {
        path: path.to_path_buf(),
        source,
    })
}

fn populate_candidates(
    plan: &mut IsolationPlan,
    closures: &BTreeMap<PathBuf, (String, BTreeSet<PathBuf>)>,
) {
    let pool: Vec<_> = plan
        .initially_enabled
        .iter()
        .filter(|path| !plan.pinned_closure.contains(path))
        .cloned()
        .collect();
    for path in &pool {
        let (name, closure) = &closures[path];
        // Mutually required mods form an inseparable component. Its
        // lexicographically first member represents it deterministically. A
        // mod that is merely required by another stays its own candidate, so
        // a dependency can still be tested without the mods requiring it.
        let merged_into_other = pool.iter().any(|other| {
            other < path && closures[other].1.contains(path) && closure.contains(other)
        });
        if !merged_into_other {
            plan.candidates.push(IsolationCandidate {
                root: path.clone(),
                name: name.clone(),
                closure: closure.iter().cloned().collect(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use std::time::Duration;

    use ephervex_model::LoaderSelection;
    use ephervex_storage::{NewClient, Paths};

    use super::*;
    use crate::error::CoreError;
    use crate::verify::RepairRefusal;

    fn client_without_mods(root: &Path) -> (Paths, InstalledHost) {
        let paths = Paths::rooted_at(root);
        let app = App::open_at(paths.clone()).expect("open app");
        let client = app
            .create_client_for_test(NewClient::new(
                "Isolation",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("create client");
        let store =
            ephervex_pack::SourceStore::new(ephervex_storage::metadata::source_dir(&client.root));
        store
            .write_recipe(&ephervex_pack::PackRecipe::for_manual_instance(
                "Isolation",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("write the recipe");
        (paths, InstalledHost::Instance(client.id))
    }

    fn request() -> IsolationRequest {
        IsolationRequest {
            pinned: Vec::new(),
            accept_unrecorded: false,
            accept_missing: false,
            accept_unknown: false,
            linked_servers: Vec::new(),
        }
    }

    #[test]
    fn starting_a_session_waits_for_a_mod_change_in_progress() {
        let base = tempfile::tempdir().expect("temp dir");
        let (paths, host) = client_without_mods(base.path());
        let holder = App::open_at(paths.clone()).expect("open app");
        let change =
            crate::host_recipe_gate::hold_blocking(holder.registry(), host).expect("the gate");

        let starting = std::thread::spawn({
            let paths = paths.clone();
            move || {
                App::open_at(paths)
                    .expect("open app")
                    .begin_isolation(host, request(), &CancellationToken::new())
                    .map(drop)
            }
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            !starting.is_finished(),
            "the session started under a change"
        );

        drop(change);
        starting
            .join()
            .expect("the starting thread finishes")
            .expect("the session starts once the change is done");
        let app = App::open_at(paths).expect("open app");
        assert!(app.isolation_state(host).expect("state").is_some());
    }

    #[test]
    fn starting_a_session_stops_waiting_for_a_mod_change_when_canceled() {
        let base = tempfile::tempdir().expect("temp dir");
        let (paths, host) = client_without_mods(base.path());
        let holder = App::open_at(paths.clone()).expect("open app");
        let _change =
            crate::host_recipe_gate::hold_blocking(holder.registry(), host).expect("the gate");
        let cancel = CancellationToken::new();

        let starting = std::thread::spawn({
            let cancel = cancel.clone();
            let paths = paths.clone();
            move || {
                App::open_at(paths)
                    .expect("open app")
                    .begin_isolation(host, request(), &cancel)
                    .map(drop)
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        cancel.cancel();

        let result = starting.join().expect("the starting thread finishes");
        assert!(result.is_err_and(|error| error.is_cancellation()));
        let app = App::open_at(paths).expect("open app");
        assert!(app.isolation_state(host).expect("state").is_none());
    }

    #[test]
    fn a_mod_change_that_waited_for_the_gate_is_refused_once_a_session_exists() {
        let base = tempfile::tempdir().expect("temp dir");
        let (paths, host) = client_without_mods(base.path());
        let app = App::open_at(paths).expect("open app");
        app.begin_isolation(host, request(), &CancellationToken::new())
            .expect("the session starts");

        let refused = app.hold_mod_change_blocking(host);

        assert!(matches!(
            refused,
            Err(CoreError::ChangeRefused {
                reason: RepairRefusal::IsolationActive
            })
        ));
        // The refusal released the gate it took.
        drop(crate::host_recipe_gate::hold_blocking(app.registry(), host).expect("the gate"));
    }

    #[test]
    fn a_contradiction_with_the_starting_configuration_is_stored_without_a_round_number() {
        let stored = RoundContradiction {
            reproducing_round: None,
            conflicting_round: 3,
        };
        let json = serde_json::to_string(&stored).expect("serialize");
        assert_eq!(json, r#"{"reproducing_round":0,"conflicting_round":3}"#);
        assert_eq!(
            serde_json::from_str::<RoundContradiction>(&json).expect("deserialize"),
            stored
        );

        let earlier = RoundContradiction {
            reproducing_round: Some(2),
            conflicting_round: 3,
        };
        let json = serde_json::to_string(&earlier).expect("serialize");
        assert_eq!(
            serde_json::from_str::<RoundContradiction>(&json).expect("deserialize"),
            earlier
        );
    }
}
