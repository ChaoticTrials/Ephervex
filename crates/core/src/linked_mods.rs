//! Carrying one explicit client mod decision to that client's linked servers.
//!
//! # The rule the whole module exists to hold
//!
//! > The exact root release the client ends up with is the exact root release
//! > every selected linked server is evaluated for.
//!
//! Not "the newest release that fits the server", and not "whatever the
//! server's dependency resolution happens to prefer". Running the newest-
//! compatible search once per target is how one click ends up producing client
//! v5, server A v4, and server B v6 — three different builds of the mod the
//! user was trying to reproduce a bug with, which is the opposite of
//! synchronization. A release that does not fit a server makes *that server*
//! ineligible and nothing else; the client operation carries on without it.
//!
//! Dependencies are the other half of the same rule, inverted. They are
//! resolved per target, against that server's own Minecraft release, loader,
//! and installed set, because a server legitimately needs things a client does
//! not. Only the root is pinned.
//!
//! # Provenance
//!
//! A server reconstructed from an imported pack gets the pack's content through
//! reconstruction, and those entries stay
//! [`PackDeclared`](ephervex_model::ModOrigin::PackDeclared): the pack's
//! declaration is a historical record, not a wish list, so nothing here
//! rewrites one to pretend a later mod or a later release shipped with it. A
//! mod synced afterwards is
//! [`UserSelected`](ephervex_model::ModOrigin::UserSelected) on the server, and
//! what it drags in is
//! [`RequiredDependency`](ephervex_model::ModOrigin::RequiredDependency),
//! exactly as on a client. The three stay tellable apart in the server's own
//! retained recipe, which is where the server's ownership is proven and
//! re-read after a restart.
//!
//! # Not globally atomic, on purpose
//!
//! Each target's mutation is one transaction with the existing plan → fetch →
//! retire → write → publish → discard ordering, so a failure leaves *that*
//! target exactly as it was. Several targets are not one transaction and are
//! not pretended to be: there is no cross-instance filesystem transaction to
//! have, and compensating by undoing a target that succeeded would destroy
//! working state to make a report look tidier. The outcome is per target and
//! says which ones succeeded.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ephervex_download::{CacheLayout, OperationReporter};
use ephervex_mod_platform::{
    Compatibility, IncompatibilityReason, InstalledPolicy, InstanceTarget, ModInstallPlan,
    ModPlatformError, ModProject, ModVersionInfo, PlanWarning, PlannedMod, SideSupport,
};
use ephervex_model::{AttentionReason, InstanceId, LoaderSelection, ModProvider, ServerId};
use ephervex_pack::{
    ArtifactFetch, ManagedMutation, ManagedMutationReport, ManagedProject, OptionalSelection,
    PackFileRecipe, PackRecipe, PackSide, SideRequirement, SourceStore,
};
use ephervex_storage::ServerRecord;
use tokio_util::sync::CancellationToken;
use tracing::{info, instrument, warn};

use crate::app::App;
use crate::error::{CoreError, CoreResult, ProvidedDependency};
use crate::mods::{
    InstalledHost, InstalledMods, ModInstallRequest, ResolvePolicy, side_requirement,
};
use crate::mutation::{
    DependencyScope, ModMutation, ModMutationPlan, ModVersionChoice, PlannedFile,
};

/// Which client mod decision is being carried to linked servers.
///
/// One request type rather than four entry points, because everything after
/// "which exact release does the client end up with" is identical for all of
/// them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkedModRequest {
    /// A mod chosen by name that the client does not have yet.
    Install {
        /// The catalog the project reference below belongs to.
        provider: ModProvider,
        project: String,
        /// The exact release to install. `None` takes the newest that fits the
        /// *client*, which is what choosing a mod by name in a browser means.
        ///
        /// A confirmation is produced from a plan and applied afterwards, and
        /// the catalog can publish a release in between. So once planning has
        /// resolved one, whatever applies that plan pins it here: a
        /// confirmation that named one release and installed another would be
        /// the substitution this launcher exists not to do, and it would hand
        /// every selected linked server a release the user never saw.
        version: Option<String>,
    },
    /// An exact release, for a mod the client already has.
    ChangeVersion {
        target: PathBuf,
        version: String,
    },
    /// A release that fits the *client*, for a mod it already has.
    Update {
        target: PathBuf,
        /// The exact release to move to. `None` takes the newest that fits the
        /// client.
        ///
        /// Pinned for the same reason as [`Self::Install`]: whatever applies a
        /// confirmed plan names the release the plan resolved, so a release
        /// published after the confirmation cannot reach the client or any
        /// selected server unseen.
        version: Option<String>,
    },
    Remove {
        target: PathBuf,
    },
}

impl LinkedModRequest {
    /// A stable identifier for `--json` output and frontend state.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Install { .. } => "install",
            Self::ChangeVersion { .. } => "change-version",
            Self::Update { .. } => "update",
            Self::Remove { .. } => "remove",
        }
    }

    /// The mod this acts on, for the operations that name one.
    #[must_use]
    pub fn target(&self) -> Option<&Path> {
        match self {
            Self::Install { .. } => None,
            Self::ChangeVersion { target, .. }
            | Self::Update { target, .. }
            | Self::Remove { target } => Some(target),
        }
    }

    /// Whether this operation takes the mod away rather than putting one there.
    #[must_use]
    pub const fn is_removal(&self) -> bool {
        matches!(self, Self::Remove { .. })
    }
}

/// The one release a linked operation is about.
///
/// Provider-neutral: the provider is a field, not a type. Nothing below this
/// point knows which catalog it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedModRoot {
    pub provider: ModProvider,
    pub project_id: String,
    /// The project's title where the provider published one, and the mod's own
    /// file name otherwise.
    pub name: String,
    /// The exact release every selected server is evaluated for. `None` only
    /// for a removal, which names no release.
    pub version_id: Option<String>,
    pub version_number: Option<String>,
    /// What the project declares about the server side, verbatim. `Unknown`
    /// stays `Unknown`: it is not a synonym for `Required`.
    pub server_side: SideRequirement,
}

/// Why a linked server cannot take part in this operation.
///
/// Typed rather than a sentence, because each of these is a different thing for
/// a user to do something about, and a frontend that had to infer them from a
/// failed mutation would be re-deciding policy that belongs here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkedTargetBlock {
    /// The project declares that it does not support servers at all.
    ServerUnsupported,
    /// The exact release does not list this server's Minecraft version.
    IncompatibleMinecraft { supported: Vec<String> },
    /// The exact release does not list this server's loader.
    IncompatibleLoader { supported: Vec<String> },
    /// The release exists but cannot be installed here: withdrawn, a
    /// dependency that does not fit this server, or a conflicting pin. Never a
    /// reason to look for a different release.
    ExactReleaseUnavailable,
    /// The server has no complete base installation yet.
    ServerNotInstalled,
    /// The relationship this plan assumed is gone.
    NoLongerLinked,
    /// The catalog could not be reached, so nothing about this target can be
    /// established. Its state is left exactly as it is.
    ProviderUnavailable,
    /// The server's own retained desired state could not be read, so there is
    /// nothing to prove ownership against.
    StateUnavailable,
    /// An isolation session owns which of the server's mods are enabled, so
    /// its mod set cannot change until the session ends.
    IsolationActive,
    /// The server's pack declares this mod. Pack-owned content is reconstructed,
    /// never independently mutated.
    PackOwned,
    /// Another of this server's mods requires this one, and the sync would
    /// remove it. A release another mod lists is a warning, not this.
    ServerDependency,
    /// Syncing this release would also move another of this server's mods,
    /// which its pack declared or a person chose.
    MovesAnotherMod,
}

impl LinkedTargetBlock {
    /// The `ephervex-i18n` message id explaining this to a user.
    #[must_use]
    pub const fn message_id(&self) -> &'static str {
        match self {
            Self::ServerUnsupported => "linked-target-server-unsupported",
            Self::IncompatibleMinecraft { .. } => "linked-target-incompatible-minecraft",
            Self::IncompatibleLoader { .. } => "linked-target-incompatible-loader",
            Self::ExactReleaseUnavailable => "linked-target-exact-release-unavailable",
            Self::ServerNotInstalled => "linked-target-server-not-installed",
            Self::NoLongerLinked => "linked-target-no-longer-linked",
            Self::ProviderUnavailable => "linked-target-provider-unavailable",
            Self::StateUnavailable => "linked-target-state-unavailable",
            Self::IsolationActive => "linked-target-isolation-active",
            Self::PackOwned => "linked-target-pack-owned",
            Self::ServerDependency => "linked-target-server-dependency",
            Self::MovesAnotherMod => "linked-target-moves-another-mod",
        }
    }

    /// A stable identifier for `--json` output and frontend state.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::ServerUnsupported => "server-unsupported",
            Self::IncompatibleMinecraft { .. } => "incompatible-minecraft",
            Self::IncompatibleLoader { .. } => "incompatible-loader",
            Self::ExactReleaseUnavailable => "exact-release-unavailable",
            Self::ServerNotInstalled => "server-not-installed",
            Self::NoLongerLinked => "no-longer-linked",
            Self::ProviderUnavailable => "provider-unavailable",
            Self::StateUnavailable => "state-unavailable",
            Self::IsolationActive => "isolation-active",
            Self::PackOwned => "pack-owned",
            Self::ServerDependency => "server-dependency",
            Self::MovesAnotherMod => "moves-another-mod",
        }
    }
}

/// What this operation would do to one linked server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkedTargetState {
    /// The server does not have this project and would receive the exact root
    /// release the client chose.
    WillInstall,
    /// The server manages this project at another release and would move to the
    /// exact one the client chose.
    WillChangeVersion {
        from: String,
        to: String,
    },
    /// The server's record already names this exact release and its jar is
    /// gone, so the operation puts it back without changing what is recorded.
    WillRepair,
    /// The server durably manages this synced root and would give it up.
    WillRemove,
    /// The server already has exactly this release. Nothing is written.
    AlreadyCurrent,
    /// The server never received this root, so a removal has nothing to take
    /// from it.
    NotPresent,
    Blocked(LinkedTargetBlock),
}

impl LinkedTargetState {
    /// Whether carrying this out would write to the server.
    #[must_use]
    pub const fn is_actionable(&self) -> bool {
        matches!(
            self,
            Self::WillInstall
                | Self::WillChangeVersion { .. }
                | Self::WillRepair
                | Self::WillRemove
        )
    }

    /// Why the server cannot take part, when it cannot.
    #[must_use]
    pub const fn block(&self) -> Option<&LinkedTargetBlock> {
        match self {
            Self::Blocked(block) => Some(block),
            _ => None,
        }
    }

    /// The `ephervex-i18n` message id naming this state to a user.
    #[must_use]
    pub const fn message_id(&self) -> &'static str {
        match self {
            Self::WillInstall => "linked-target-will-install",
            Self::WillChangeVersion { .. } => "linked-target-will-change-version",
            Self::WillRepair => "linked-target-will-repair",
            Self::WillRemove => "linked-target-will-remove",
            Self::AlreadyCurrent => "linked-target-already-current",
            Self::NotPresent => "linked-target-not-present",
            Self::Blocked(block) => block.message_id(),
        }
    }

    /// A stable identifier for `--json` output and frontend state.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::WillInstall => "will-install",
            Self::WillChangeVersion { .. } => "will-change-version",
            Self::WillRepair => "will-repair",
            Self::WillRemove => "will-remove",
            Self::AlreadyCurrent => "already-current",
            Self::NotPresent => "not-present",
            Self::Blocked(block) => block.as_str(),
        }
    }
}

/// One linked server, as a confirmation has to show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedTargetPlan {
    /// The stable identity everything is keyed on. Never a list position: a
    /// server deleted while a confirmation is open must not let the next one
    /// inherit its row.
    pub server: ServerId,
    pub name: String,
    /// The server's *own* current release and loader, not the client's.
    pub minecraft_version: String,
    pub loader: LoaderSelection,
    pub state: LinkedTargetState,
    /// Whether this target starts selected. A server that already manages
    /// the root stays in step, one that does not joins only when the project
    /// declares the server side required, and a blocked target is never
    /// selected.
    pub selected_by_default: bool,
    /// Mods this target would write, the root first.
    pub installs: Vec<PlannedFile>,
    /// Mods this target would take away: the root for a removal, plus whatever
    /// automatic dependency is left with no owner.
    pub removes: Vec<PlannedFile>,
    /// True when the catalog could not confirm which of this server's
    /// dependencies are still needed, so none were collected.
    pub orphans_unprovable: bool,
    /// What resolving this server's graph found worth saying, such as a
    /// release another of its mods lists and this target does not use.
    pub warnings: Vec<PlanWarning>,
}

impl LinkedTargetPlan {
    /// Dependencies this target would take away, which is what a confirmation
    /// has to show before it is honest.
    pub fn collected_dependencies(&self) -> impl Iterator<Item = &PlannedFile> {
        self.removes
            .iter()
            .filter(|file| file.origin.is_dependency())
    }
}

/// What the client half of the operation would do.
///
/// Two shapes because they genuinely are two: an install resolves a graph, and
/// a change, update, or removal works out what the instance would lose. Both
/// already exist and both are what the frontends render.
#[derive(Debug, Clone)]
pub enum ClientModPlan {
    Install(Box<ModInstallPlan>),
    Mutate(Box<ModMutationPlan>),
}

/// Everything one linked operation would do, worked out without writing.
#[derive(Debug, Clone)]
pub struct LinkedModPlan {
    pub client: InstanceId,
    pub request: LinkedModRequest,
    pub root: LinkedModRoot,
    pub client_plan: ClientModPlan,
    /// One entry per linked server, whether or not it can take part. A target
    /// nothing can be done with is still shown, with the reason.
    pub targets: Vec<LinkedTargetPlan>,
}

impl LinkedModPlan {
    /// The targets a user may choose.
    pub fn actionable_targets(&self) -> impl Iterator<Item = &LinkedTargetPlan> {
        self.targets
            .iter()
            .filter(|target| target.state.is_actionable())
    }

    /// The targets that start selected.
    #[must_use]
    pub fn default_selection(&self) -> Vec<ServerId> {
        self.targets
            .iter()
            .filter(|target| target.selected_by_default)
            .map(|target| target.server)
            .collect()
    }

    /// Whether any linked server is worth putting in front of the user.
    ///
    /// False when the client has no linked servers, and when the mod is one no
    /// server could ever run: neither is a decision, and offering an empty
    /// section as one is noise.
    #[must_use]
    pub fn has_relevant_targets(&self) -> bool {
        !self.targets.is_empty()
            && !self.targets.iter().all(|target| {
                matches!(
                    target.state,
                    LinkedTargetState::Blocked(LinkedTargetBlock::ServerUnsupported)
                )
            })
    }
}

/// Why one target's mutation failed, in terms a frontend can localize.
///
/// Not the error itself: the outcome of a multi-target operation is reported
/// after the fact and has to be cloneable and storable, and every failure the
/// application layer produces already carries a stable message id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedTargetFailure {
    pub message_id: &'static str,
    /// The failure's own words, kept exact. Technical values such as paths,
    /// versions, and hashes are not translated.
    pub detail: String,
    /// The dependency a jar already on this server provides, when that is
    /// what stopped it. Applying again with that dependency allowed to be
    /// stood in for can then succeed.
    pub provided_dependency: Option<ProvidedDependency>,
}

impl From<&CoreError> for LinkedTargetFailure {
    fn from(error: &CoreError) -> Self {
        Self {
            message_id: error.message_id(),
            detail: error.to_string(),
            provided_dependency: error.provided_dependency(),
        }
    }
}

/// Which dependencies, by project id, a jar already on each host of a linked
/// operation may stand in for.
///
/// Each host has its own set: letting a jar on the client stand in for a
/// dependency says nothing about a jar on one of its servers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkedStandIns {
    pub client: BTreeSet<String>,
    pub servers: BTreeMap<ServerId, BTreeSet<String>>,
}

impl LinkedStandIns {
    /// The set for one server, empty when it has none.
    #[must_use]
    pub fn on_server(&self, server: ServerId) -> BTreeSet<String> {
        self.servers.get(&server).cloned().unwrap_or_default()
    }
}

/// What actually happened to one linked server.
#[derive(Debug, Clone)]
pub enum LinkedTargetResult {
    /// The mutation ran. Carries what it changed.
    Applied(Box<ManagedMutationReport>),
    /// Revalidation at execution time found nothing to do here, or found the
    /// target no longer eligible. The server is untouched.
    Skipped(LinkedTargetState),
    /// The mutation failed. The server keeps the state it had.
    Failed(LinkedTargetFailure),
}

impl LinkedTargetResult {
    #[must_use]
    pub const fn succeeded(&self) -> bool {
        matches!(self, Self::Applied(_))
    }

    /// A stable identifier for `--json` output and frontend state.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Applied(_) => "applied",
            Self::Skipped(_) => "skipped",
            Self::Failed(_) => "failed",
        }
    }
}

/// One target's result, keyed by the server it belongs to.
#[derive(Debug, Clone)]
pub struct LinkedTargetOutcome {
    pub server: ServerId,
    pub name: String,
    pub result: LinkedTargetResult,
}

/// What the client half of the operation did.
#[derive(Debug)]
pub enum ClientModOutcome {
    Installed(Box<InstalledMods>),
    Mutated(Box<ModMutation>),
}

/// The result of one linked operation, per target.
///
/// Deliberately not reduced to a single success or failure. "The client and one
/// server succeeded and the other server was already running" is the truth, and
/// a frontend that showed one red toast would be hiding two successful targets
/// and inviting the user to run the whole thing again.
#[derive(Debug)]
pub struct LinkedModOutcome {
    pub client: ClientModOutcome,
    pub root: LinkedModRoot,
    /// One entry per server the caller selected, in the order they were given.
    pub targets: Vec<LinkedTargetOutcome>,
}

impl LinkedModOutcome {
    /// Servers this operation actually changed.
    pub fn succeeded(&self) -> impl Iterator<Item = &LinkedTargetOutcome> {
        self.targets
            .iter()
            .filter(|target| target.result.succeeded())
    }

    /// Servers this operation did not change, whether refused or failed.
    pub fn unfinished(&self) -> impl Iterator<Item = &LinkedTargetOutcome> {
        self.targets
            .iter()
            .filter(|target| !target.result.succeeded())
    }

    /// Whether some targets succeeded and others did not, which is the case a
    /// single-line report cannot tell the truth about.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.succeeded().count() > 0 && self.unfinished().count() > 0
    }
}

/// Whether a target starts selected.
///
/// The policy, in one place so it cannot be re-decided per screen:
///
/// * a server that **already manages this root** stays in step by default — a
///   version change, a repair, or a removal on such a server is the operation
///   the user just asked for, applied where they already applied it;
/// * a server that does **not** have the root yet joins by default only when
///   the project declares the server side `required`;
/// * `optional` and `unknown` are offered and never preselected. They are
///   different statements — one is the author saying "your choice", the other
///   is the author saying nothing — and neither is a reason to write to a
///   server the user did not ask about;
/// * nothing blocked is ever selected.
#[must_use]
fn default_selection(state: &LinkedTargetState, server_side: SideRequirement) -> bool {
    match state {
        LinkedTargetState::WillChangeVersion { .. }
        | LinkedTargetState::WillRepair
        | LinkedTargetState::WillRemove => true,
        LinkedTargetState::WillInstall => server_side == SideRequirement::Required,
        _ => false,
    }
}

/// Everything one target's transaction needs, kept from planning so that
/// executing does not resolve the same graph twice.
#[derive(Debug)]
struct TargetMutation {
    game_dir: PathBuf,
    retired_dir: PathBuf,
    store: SourceStore,
    recipe: PackRecipe,
    upserts: Vec<PackFileRecipe>,
    removals: Vec<ManagedProject>,
    /// The dependencies among `upserts`, by logical path.
    dependencies: BTreeMap<PathBuf, PlannedMod>,
}

/// A planned target, plus what carrying it out would take.
#[derive(Debug)]
struct ResolvedTarget {
    plan: LinkedTargetPlan,
    /// Present exactly when [`LinkedTargetState::is_actionable`] is true.
    mutation: Option<TargetMutation>,
}

impl App {
    /// Works out what one linked mod operation would do to the client and to
    /// every server linked to it.
    ///
    /// Nothing is written. Every server is evaluated against its own current
    /// Minecraft release, loader, runtime state, and desired state — the
    /// client's compatibility result is never taken as proof for a server,
    /// because a linked server's exact loader build can be changed
    /// independently and often has been.
    #[instrument(skip(self, reporter, cancel), fields(client = %client, operation = request.as_str()))]
    pub async fn plan_linked_mod_operation(
        &self,
        client: InstanceId,
        request: &LinkedModRequest,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<LinkedModPlan> {
        let (client_plan, root, release) = self.client_half(client, request, reporter).await?;

        let mut targets = Vec::new();
        for server in self.linked_server_ids(client)? {
            if let Some(resolved) = self
                .resolve_target(client, server, &root, release.as_ref(), reporter, cancel)
                .await
            {
                targets.push(resolved.plan);
            }
        }

        Ok(LinkedModPlan {
            client,
            request: request.clone(),
            root,
            client_plan,
            targets,
        })
    }

    /// Carries out one linked mod operation on the client and the chosen
    /// servers.
    ///
    /// The client runs first and its failure aborts the whole operation: the
    /// exact release the servers are evaluated for is defined by what the
    /// client ends up with, so there is nothing to synchronize to.
    ///
    /// After that, each server is revalidated from scratch and mutated in its
    /// own transaction. A target that has become ineligible is skipped and one
    /// whose mutation fails keeps its previous state; neither stops the rest.
    pub async fn apply_linked_mod_operation(
        &self,
        client: InstanceId,
        request: &LinkedModRequest,
        servers: &[ServerId],
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<LinkedModOutcome> {
        self.apply_linked_mod_operation_using_installed(
            client,
            request,
            servers,
            &LinkedStandIns::default(),
            reporter,
            cancel,
        )
        .await
    }

    /// [`Self::apply_linked_mod_operation`], letting a jar already on the
    /// client or on a server stand in there for the dependencies
    /// `installed_may_stand_in` names for that host.
    ///
    /// A dependency is left out on a host only where that host does not record
    /// it yet and one enabled jar there declares every mod id its file does,
    /// and each report names the jar that stands in. Nothing stands in for the
    /// mod the operation is about.
    #[instrument(
        skip(self, request, servers, installed_may_stand_in, reporter, cancel),
        fields(client = %client, operation = request.as_str(), targets = servers.len())
    )]
    pub async fn apply_linked_mod_operation_using_installed(
        &self,
        client: InstanceId,
        request: &LinkedModRequest,
        servers: &[ServerId],
        installed_may_stand_in: &LinkedStandIns,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<LinkedModOutcome> {
        self.with_artifact_cache(Box::pin(self.apply_linked_mod_operation_holding_the_cache(
            client,
            request,
            servers,
            installed_may_stand_in,
            reporter,
            cancel,
        )))
        .await
    }

    async fn apply_linked_mod_operation_holding_the_cache(
        &self,
        client: InstanceId,
        request: &LinkedModRequest,
        servers: &[ServerId],
        installed_may_stand_in: &LinkedStandIns,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<LinkedModOutcome> {
        let (outcome, root, release) = self
            .apply_client_half(
                client,
                request,
                &installed_may_stand_in.client,
                reporter,
                cancel,
            )
            .await?;

        // Deduplicated so a frontend that sends the same server twice cannot
        // schedule two mutations of one directory, and ordered as the caller
        // gave them so the report reads the way the confirmation did.
        let mut seen = BTreeSet::new();
        let mut targets = Vec::new();
        for server in servers.iter().copied().filter(|id| seen.insert(*id)) {
            targets.push(
                self.apply_target(
                    client,
                    server,
                    &root,
                    release.as_ref(),
                    &installed_may_stand_in.on_server(server),
                    reporter,
                    cancel,
                )
                .await,
            );
        }

        info!(
            applied = targets.iter().filter(|it| it.result.succeeded()).count(),
            unfinished = targets.iter().filter(|it| !it.result.succeeded()).count(),
            "carried a mod decision to linked servers"
        );
        Ok(LinkedModOutcome {
            client: outcome,
            root,
            targets,
        })
    }

    // -- the client half --------------------------------------------------

    /// Plans the client operation and works out the exact release it names.
    async fn client_half(
        &self,
        client: InstanceId,
        request: &LinkedModRequest,
        reporter: &OperationReporter,
    ) -> CoreResult<(ClientModPlan, LinkedModRoot, Option<ModVersionInfo>)> {
        let cancel = CancellationToken::new();
        match request {
            LinkedModRequest::Install {
                provider,
                project,
                version,
            } => {
                let plan = self
                    .plan_mod_installation(
                        client,
                        &install_request(*provider, project, version.as_deref()),
                    )
                    .await?;
                let root = root_of_install(&plan);
                let release = plan.root.version.clone();
                Ok((ClientModPlan::Install(Box::new(plan)), root, Some(release)))
            }
            LinkedModRequest::ChangeVersion { target, version } => {
                let plan = self
                    .plan_mod_version_change(
                        client,
                        target,
                        &ModVersionChoice::Exact(version.clone()),
                        reporter,
                        &cancel,
                    )
                    .await?;
                self.mutation_half(plan, reporter, &cancel).await
            }
            LinkedModRequest::Update { target, version } => {
                let plan = self
                    .plan_mod_version_change(
                        client,
                        target,
                        &update_choice(version.as_deref()),
                        reporter,
                        &cancel,
                    )
                    .await?;
                self.mutation_half(plan, reporter, &cancel).await
            }
            LinkedModRequest::Remove { target } => {
                let plan = self
                    .plan_mod_removal(client, target, reporter, &cancel)
                    .await?;
                let root = root_of_removal(&plan);
                Ok((ClientModPlan::Mutate(Box::new(plan)), root, None))
            }
        }
    }

    /// Completes a change or update plan with the release and project facts the
    /// linked half needs.
    ///
    /// A mutation plan names the exact release it chose; what it does not carry
    /// is that release's own compatibility and its declared server
    /// support, and both are needed before a server can be evaluated. Both come
    /// from the catalog's metadata cache, so a repeated open costs nothing.
    async fn mutation_half(
        &self,
        plan: ModMutationPlan,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<(ClientModPlan, LinkedModRoot, Option<ModVersionInfo>)> {
        let (Some(project_id), Some(version_id)) = (&plan.project_id, &plan.candidate_version)
        else {
            // Nothing with an unproven identity gets here: the mutation plan
            // refuses first. Reaching this arm means there is no release to
            // synchronize, so no server is offered one.
            let root = root_of_removal(&plan);
            return Ok((ClientModPlan::Mutate(Box::new(plan)), root, None));
        };

        let provider = self.mod_provider(plan.provider.unwrap_or(ModProvider::Modrinth))?;
        let project = provider.project(project_id, reporter, cancel).await?;
        let release = provider
            .versions_by_id(std::slice::from_ref(version_id), reporter, cancel)
            .await?
            .into_iter()
            .find(|version| &version.id == version_id)
            .ok_or_else(|| ModPlatformError::VersionUnknown {
                provider: provider.provider(),
                version_id: version_id.clone(),
            })?;

        let root = LinkedModRoot {
            provider: project.provider,
            project_id: project.id.clone(),
            name: display_name(&project, &plan.name),
            version_id: Some(release.id.clone()),
            version_number: Some(release.version_number.clone()),
            server_side: side_requirement(release.effective_sides(&project).1),
        };
        Ok((ClientModPlan::Mutate(Box::new(plan)), root, Some(release)))
    }

    /// Runs the client operation and reports the exact release it settled on.
    async fn apply_client_half(
        &self,
        client: InstanceId,
        request: &LinkedModRequest,
        installed_may_stand_in: &BTreeSet<String>,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<(ClientModOutcome, LinkedModRoot, Option<ModVersionInfo>)> {
        match request {
            LinkedModRequest::Install {
                provider,
                project,
                version,
            } => {
                // Pinned when a confirmation named a release. The resolver
                // refuses a pin it cannot honor, so one that has been withdrawn
                // or that no longer fits fails the operation rather than
                // quietly becoming a neighboring release.
                let installed = self
                    .install_mods(
                        client,
                        &install_request(*provider, project, version.as_deref())
                            .letting_installed_stand_in_for(installed_may_stand_in.iter().cloned()),
                        reporter,
                        cancel,
                    )
                    .await?;
                let root = root_of_install(&installed.plan);
                let release = installed.plan.root.version.clone();
                Ok((
                    ClientModOutcome::Installed(Box::new(installed)),
                    root,
                    Some(release),
                ))
            }
            LinkedModRequest::ChangeVersion { target, version } => {
                let mutation = self
                    .change_managed_mod_version_using_installed(
                        client,
                        target,
                        &ModVersionChoice::Exact(version.clone()),
                        installed_may_stand_in,
                        reporter,
                        cancel,
                    )
                    .await?;
                self.applied_mutation_half(mutation, reporter, cancel).await
            }
            LinkedModRequest::Update { target, version } => {
                // The same pin ChangeVersion applies: a release that was
                // withdrawn or no longer fits fails the operation.
                let mutation = self
                    .change_managed_mod_version_using_installed(
                        client,
                        target,
                        &update_choice(version.as_deref()),
                        installed_may_stand_in,
                        reporter,
                        cancel,
                    )
                    .await?;
                self.applied_mutation_half(mutation, reporter, cancel).await
            }
            LinkedModRequest::Remove { target } => {
                let mutation = self
                    .remove_managed_mod(client, target, reporter, cancel)
                    .await?;
                let root = root_of_removal(&mutation.plan);
                Ok((ClientModOutcome::Mutated(Box::new(mutation)), root, None))
            }
        }
    }

    async fn applied_mutation_half(
        &self,
        mutation: ModMutation,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<(ClientModOutcome, LinkedModRoot, Option<ModVersionInfo>)> {
        let (_, root, release) = self
            .mutation_half(mutation.plan.clone(), reporter, cancel)
            .await?;
        Ok((ClientModOutcome::Mutated(Box::new(mutation)), root, release))
    }

    // -- one linked server ------------------------------------------------

    /// Evaluates one linked server against the exact root release.
    ///
    /// `None` when the server is gone entirely, which is the honest answer to
    /// "what would this do to it": nothing, because it is not there. Everything
    /// else, unlinked or incompatible or unreadable, is a target with a reason,
    /// because those are states a user can act on.
    async fn resolve_target(
        &self,
        client: InstanceId,
        server: ServerId,
        root: &LinkedModRoot,
        release: Option<&ModVersionInfo>,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> Option<ResolvedTarget> {
        let record = match self.server(server) {
            Ok(record) => record,
            Err(error) => {
                warn!(%server, %error, "a linked server disappeared while its target was being planned");
                return None;
            }
        };

        if record.linked_client_id != Some(client) {
            return Some(blocked(&record, root, LinkedTargetBlock::NoLongerLinked));
        }
        if !record.installation.is_installed() {
            return Some(blocked(
                &record,
                root,
                LinkedTargetBlock::ServerNotInstalled,
            ));
        }
        // The same refusal applying makes, so a confirmation never offers a
        // server the apply would turn away.
        match self.isolation_holds(InstalledHost::Server(server)) {
            Ok(false) => {}
            Ok(true) => {
                return Some(blocked(&record, root, LinkedTargetBlock::IsolationActive));
            }
            Err(error) => {
                warn!(%server, %error, "a linked server's isolation session could not be read");
                return Some(blocked(&record, root, LinkedTargetBlock::StateUnavailable));
            }
        }
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(&record.root));
        if !store.has_recipe() {
            return Some(blocked(&record, root, LinkedTargetBlock::StateUnavailable));
        }
        let recipe = match store.read_recipe() {
            Ok(recipe) => recipe,
            Err(error) => {
                warn!(%server, %error, "a linked server's retained desired state could not be read");
                return Some(blocked(&record, root, LinkedTargetBlock::StateUnavailable));
            }
        };

        // The server's own values, never the client's. A linked server's exact
        // loader build can be changed independently, so its record is the only
        // thing that says what it currently is.
        let target = InstanceTarget::new(record.minecraft_version.clone(), record.loader.kind);
        let existing = recipe
            .managed_project(root.provider, &root.project_id)
            .cloned();
        if let Some(entry) = &existing {
            // The client's own opt-in decides this for its servers too. A
            // linked server exists to reproduce one instance, so an instance
            // allowed to move a pack mod's version and a server refusing the
            // same move is the two of them disagreeing about the same pack.
            let opted_in = self
                .current_client(client)
                .is_ok_and(|client| client.allow_pack_mod_version_changes);
            if entry.origin.is_pack_owned() && !opted_in {
                return Some(blocked(&record, root, LinkedTargetBlock::PackOwned));
            }
            // Only a dependency the server has can be something another of its
            // mods needs. A record the server does not take has no jar there.
            // Taking one away is never this operation's.
            if release.is_none()
                && entry.origin.is_dependency()
                && entry.is_installed_on(PackSide::Server, &OptionalSelection::none())
            {
                return Some(blocked(&record, root, LinkedTargetBlock::ServerDependency));
            }
        }
        Some(match release {
            Some(release) => {
                self.resolve_installing_target(
                    &record, root, release, &target, recipe, store, existing, reporter, cancel,
                )
                .await
            }
            None => {
                self.resolve_removing_target(
                    &record, root, &target, recipe, store, existing, reporter, cancel,
                )
                .await
            }
        })
    }

    /// The target for an operation that puts an exact release on the server.
    #[allow(clippy::too_many_arguments)]
    async fn resolve_installing_target(
        &self,
        record: &ServerRecord,
        root: &LinkedModRoot,
        release: &ModVersionInfo,
        target: &InstanceTarget,
        recipe: PackRecipe,
        store: SourceStore,
        existing: Option<PackFileRecipe>,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ResolvedTarget {
        if root.server_side == SideRequirement::Unsupported {
            return blocked(record, root, LinkedTargetBlock::ServerUnsupported);
        }

        let Ok(provider) = self.mod_provider(root.provider) else {
            return blocked(record, root, LinkedTargetBlock::ProviderUnavailable);
        };
        let Some(loader_name) = provider.loader_name(target.loader) else {
            // A server with no mod loader cannot host mods at all. That is a
            // loader answer, and the release's own loader list is what the user
            // needs in front of it.
            return blocked(
                record,
                root,
                LinkedTargetBlock::IncompatibleLoader {
                    supported: release.loaders.clone(),
                },
            );
        };

        // The exact release, checked against this server. Never a search for a
        // release that would fit better.
        if let Compatibility::Incompatible(reasons) = release.compatibility(target, loader_name) {
            return blocked(record, root, incompatibility(&reasons, release));
        }

        let game_dir = ephervex_storage::metadata::server_game_dir(&record.root);
        let state = installing_state(existing.as_ref(), root, &game_dir);

        let request = ModInstallRequest::new(root.project_id.clone())
            .from_provider(root.provider)
            .at_version(root.version_id.clone().unwrap_or_default());
        let resolved = match self
            .resolve_for_recipe(
                target,
                Some(&recipe),
                PackSide::Server,
                &request,
                ResolvePolicy {
                    installed: InstalledPolicy::Replace,
                    // A server receiving the mod for the first time takes the
                    // client's install rule, so it keeps the releases its
                    // dependencies have as the client does.
                    dependencies_follow_pins: !matches!(state, LinkedTargetState::WillInstall),
                },
                reporter,
                cancel,
            )
            .await
        {
            Ok(resolved) => resolved,
            Err(error) => return blocked(record, root, resolution_block(&error)),
        };

        if let Some(block) = unmovable_mod_block(&recipe, &resolved, &root.project_id) {
            return blocked(record, root, block);
        }

        // A provider file name that cannot safely name a destination is refused
        // rather than sanitized into one that writes somewhere.
        let Some((upserts, dependencies)) = server_upserts(&resolved, &root.project_id) else {
            return blocked(record, root, LinkedTargetBlock::ExactReleaseUnavailable);
        };

        // Orphans are only collected when something actually leaves the graph.
        // An install adds; making it also sweep an unrelated dependency the
        // server has carried for months would be a second operation nobody
        // asked for.
        let (removes, orphans_unprovable) =
            if matches!(state, LinkedTargetState::WillChangeVersion { .. }) {
                self.orphaned_dependencies(
                    &DependencyScope {
                        recipe: &recipe,
                        side: PackSide::Server,
                        target,
                        provider: root.provider,
                    },
                    root.version_id
                        .as_deref()
                        .map(|version| (root.project_id.as_str(), version)),
                    &[],
                    reporter,
                    cancel,
                )
                .await
            } else {
                (Vec::new(), false)
            };

        let installs = upserts
            .iter()
            .map(|entry| planned_from_entry(entry, &resolved))
            .collect();
        let removals = removals_of(root.provider, &removes);
        let plan = LinkedTargetPlan {
            server: record.id,
            name: record.name.clone(),
            minecraft_version: record.minecraft_version.clone(),
            loader: record.loader.clone(),
            selected_by_default: default_selection(&state, root.server_side),
            installs,
            removes,
            orphans_unprovable,
            warnings: resolved.warnings.clone(),
            state: state.clone(),
        };
        let mutation = state.is_actionable().then(|| TargetMutation {
            game_dir,
            retired_dir: ephervex_storage::metadata::retired_dir(&record.root),
            store,
            recipe,
            upserts,
            removals,
            dependencies,
        });
        ResolvedTarget { plan, mutation }
    }

    /// The target for an operation that takes a synced root off the server.
    #[allow(clippy::too_many_arguments)]
    async fn resolve_removing_target(
        &self,
        record: &ServerRecord,
        root: &LinkedModRoot,
        target: &InstanceTarget,
        recipe: PackRecipe,
        store: SourceStore,
        existing: Option<PackFileRecipe>,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ResolvedTarget {
        // Ownership has to be proven, not inferred. A server that never
        // received this root gains no removal target, and a jar that merely
        // shares the client's file name is not evidence of anything.
        let Some(entry) = existing
            .filter(|entry| entry.is_installed_on(PackSide::Server, &OptionalSelection::none()))
        else {
            return unactionable(record, root, LinkedTargetState::NotPresent);
        };
        let Some(recorded) = entry.recorded_mod() else {
            return unactionable(record, root, LinkedTargetState::NotPresent);
        };

        let mut removes = vec![crate::mutation::planned_from_recorded(&recorded)];
        let (orphans, orphans_unprovable) = self
            .orphaned_dependencies(
                &DependencyScope {
                    recipe: &recipe,
                    side: PackSide::Server,
                    target,
                    provider: root.provider,
                },
                None,
                &[root.project_id.as_str()],
                reporter,
                cancel,
            )
            .await;
        removes.extend(orphans);

        let removals = removals_of(root.provider, &removes);
        let state = LinkedTargetState::WillRemove;
        let plan = LinkedTargetPlan {
            server: record.id,
            name: record.name.clone(),
            minecraft_version: record.minecraft_version.clone(),
            loader: record.loader.clone(),
            selected_by_default: default_selection(&state, root.server_side),
            installs: Vec::new(),
            removes,
            orphans_unprovable,
            warnings: Vec::new(),
            state,
        };
        ResolvedTarget {
            plan,
            mutation: Some(TargetMutation {
                game_dir: ephervex_storage::metadata::server_game_dir(&record.root),
                retired_dir: ephervex_storage::metadata::retired_dir(&record.root),
                store,
                recipe,
                upserts: Vec::new(),
                removals,
                dependencies: BTreeMap::new(),
            }),
        }
    }

    /// Revalidates one target and, if it still holds, mutates it.
    #[allow(clippy::too_many_arguments)]
    async fn apply_target(
        &self,
        client: InstanceId,
        server: ServerId,
        root: &LinkedModRoot,
        release: Option<&ModVersionInfo>,
        installed_may_stand_in: &BTreeSet<String>,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> LinkedTargetOutcome {
        let failed = |error: &CoreError| LinkedTargetOutcome {
            server,
            name: self
                .server(server)
                .map_or_else(|_| server.to_string(), |record| record.name),
            result: LinkedTargetResult::Failed(LinkedTargetFailure::from(error)),
        };
        if let Err(error) = self.refuse_mod_change_during_isolation(InstalledHost::Server(server)) {
            return failed(&error);
        }

        // Held from reading the server's recipe to committing it, and checked
        // again under the gate because a session can start while this waits.
        let _gate = match self
            .hold_mod_change(InstalledHost::Server(server), cancel)
            .await
        {
            Ok(gate) => gate,
            Err(error) => return failed(&error),
        };
        // Planned again from scratch rather than trusted. A server can be
        // started, unlinked, deleted, or moved to another loader build between
        // a confirmation opening and the user pressing apply, and asking again
        // with the same exact pin is the only way to notice.
        let Some(resolved) = self
            .resolve_target(client, server, root, release, reporter, cancel)
            .await
        else {
            return LinkedTargetOutcome {
                server,
                name: server.to_string(),
                result: LinkedTargetResult::Skipped(LinkedTargetState::Blocked(
                    LinkedTargetBlock::NoLongerLinked,
                )),
            };
        };

        let ResolvedTarget { plan, mutation } = resolved;
        let Some(mutation) = mutation else {
            return LinkedTargetOutcome {
                server,
                name: plan.name,
                result: LinkedTargetResult::Skipped(plan.state),
            };
        };

        let result = match self
            .commit_target(server, mutation, installed_may_stand_in, reporter, cancel)
            .await
        {
            Ok(report) => LinkedTargetResult::Applied(Box::new(report)),
            Err(error) => {
                warn!(%server, %error, "a linked server kept its previous mods after a failed mutation");
                LinkedTargetResult::Failed(LinkedTargetFailure::from(&error))
            }
        };
        LinkedTargetOutcome {
            server,
            name: plan.name,
            result,
        }
    }

    /// Runs one server's mutation transaction.
    ///
    /// The same transaction a client mutation uses, against the server's own
    /// desired state, game directory, and scratch. Artifacts come out of the
    /// shared verified cache, so a root both sides need is fetched once and the
    /// client's installed jar — mutable instance state — is never the source.
    async fn commit_target(
        &self,
        server: ServerId,
        mutation: TargetMutation,
        installed_may_stand_in: &BTreeSet<String>,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<ManagedMutationReport> {
        let TargetMutation {
            game_dir,
            retired_dir,
            store,
            mut recipe,
            upserts,
            removals,
            dependencies,
        } = mutation;
        let may_stand_in: BTreeSet<PathBuf> = dependencies
            .iter()
            .filter(|(_, planned)| installed_may_stand_in.contains(&planned.project.id))
            .map(|(path, _)| path.clone())
            .collect();

        let manager = self.artifact_manager()?;
        let result = ephervex_pack::mutate_managed(ManagedMutation {
            recipe: &mut recipe,
            upserts: &upserts,
            removals: &removals,
            side: PackSide::Server,
            game_dir: &game_dir,
            retired_dir: &retired_dir,
            store: &store,
            installed_may_stand_in: &may_stand_in,
            installed_must_stand_in: &BTreeSet::new(),
            fetch: ArtifactFetch {
                manager: &manager,
                cache: &CacheLayout::new(self.paths().cache_dir()),
                // Every address a recipe entry carries was already checked when
                // it was recorded. Whether fetching one needs a credential is
                // its provider's business, and is asked per file.
                credentials: &self.provider_credentials(),
                reporter,
                cancel,
            },
        })
        .await;

        let recovery_needed = match &result {
            Ok(report) => !report.recovery_issues.is_empty(),
            Err(error) => !error.recovery_issues().is_empty(),
        };
        if recovery_needed
            && let Err(error) =
                self.add_server_attention(server, AttentionReason::InterruptedMutation)
        {
            warn!(%error, "an interrupted mutation could not be recorded on the server");
        }

        result.map_err(|error| {
            let dependencies = dependencies
                .iter()
                .map(|(path, planned)| (path.clone(), planned))
                .collect();
            crate::mods::dependency_refusal(CoreError::from(error), &dependencies, |projects| {
                CoreError::ModChangeServerSupportUnconfirmed { projects }
            })
        })
    }
}

/// A target that cannot take part, with the reason.
fn blocked(
    record: &ServerRecord,
    root: &LinkedModRoot,
    block: LinkedTargetBlock,
) -> ResolvedTarget {
    unactionable(record, root, LinkedTargetState::Blocked(block))
}

/// A target with nothing to do, whatever the reason.
fn unactionable(
    record: &ServerRecord,
    root: &LinkedModRoot,
    state: LinkedTargetState,
) -> ResolvedTarget {
    ResolvedTarget {
        plan: LinkedTargetPlan {
            server: record.id,
            name: record.name.clone(),
            minecraft_version: record.minecraft_version.clone(),
            loader: record.loader.clone(),
            selected_by_default: default_selection(&state, root.server_side),
            installs: Vec::new(),
            removes: Vec::new(),
            orphans_unprovable: false,
            warnings: Vec::new(),
            state,
        },
        mutation: None,
    }
}

/// What the exact release would do to a server that has, or does not have, the
/// project already.
fn installing_state(
    existing: Option<&PackFileRecipe>,
    root: &LinkedModRoot,
    game_dir: &Path,
) -> LinkedTargetState {
    let wanted = root.version_id.as_deref().unwrap_or_default();
    // An entry the server's own record does not take is not one of its mods,
    // however it came to be in the recipe. Reconstruction copies the client's
    // desired state, so a client-only file has an entry here and no jar.
    let Some(entry) = existing
        .filter(|entry| entry.is_installed_on(PackSide::Server, &OptionalSelection::none()))
    else {
        return LinkedTargetState::WillInstall;
    };

    let installed = entry
        .identity
        .as_ref()
        .and_then(|identity| identity.version_id.as_deref())
        .unwrap_or_default();
    if installed != wanted {
        return LinkedTargetState::WillChangeVersion {
            from: installed.to_owned(),
            to: wanted.to_owned(),
        };
    }
    if game_dir.join(&entry.logical_path).is_file() {
        LinkedTargetState::AlreadyCurrent
    } else {
        // The record is right and the jar is gone. Putting it back is a repair,
        // not a change: nothing about what the server records moves.
        LinkedTargetState::WillRepair
    }
}

/// The recipe entries a server takes from a resolved plan, and the dependencies
/// among them by logical path. `None` when a provider file name cannot safely
/// name a destination.
fn server_upserts(
    resolved: &ModInstallPlan,
    root_project: &str,
) -> Option<(Vec<PackFileRecipe>, BTreeMap<PathBuf, PlannedMod>)> {
    let mut upserts = Vec::new();
    let mut dependencies = BTreeMap::new();
    for planned in server_applicable(resolved) {
        let entry =
            crate::mods::recipe_entry_for(planned, resolved.provider, PackSide::Server).ok()?;
        if planned.project.id != root_project {
            dependencies.insert(entry.logical_path.clone(), planned.clone());
        }
        upserts.push(entry);
    }
    // Nothing stands in for the mod being synced, even where a dependency
    // shares its file.
    for entry in upserts.iter().filter(|entry| {
        entry
            .identity
            .as_ref()
            .and_then(|identity| identity.project_id.as_deref())
            == Some(root_project)
    }) {
        dependencies.remove(&entry.logical_path);
    }
    Some((upserts, dependencies))
}

/// The planned mods a server may actually take.
///
/// A dependency the server already holds at the resolved release is left as it
/// is, so the preview lists only what is written.
///
/// A dependency whose release declares `unsupported` on servers is left out —
/// that is the author saying it cannot run there. `unknown` is not: an
/// undeclared side is not a statement that the mod is client-only, and a
/// required dependency of something the server is running is needed by it.
fn server_applicable(plan: &ModInstallPlan) -> Vec<&PlannedMod> {
    crate::mutation::written_mods(plan)
        .into_iter()
        .filter(|planned| planned.server_side() != SideSupport::Unsupported)
        .collect()
}

/// The first incompatibility, as a target block.
fn incompatibility(
    reasons: &[IncompatibilityReason],
    release: &ModVersionInfo,
) -> LinkedTargetBlock {
    match reasons.first() {
        Some(IncompatibilityReason::Loader { .. }) => LinkedTargetBlock::IncompatibleLoader {
            supported: release.loaders.clone(),
        },
        // A Minecraft mismatch is the more useful of the two to lead with when
        // both are true: a server on another release is a different situation
        // from one on another loader.
        _ => LinkedTargetBlock::IncompatibleMinecraft {
            supported: release.game_versions.clone(),
        },
    }
}

/// Why resolution against a server failed, as something to show.
///
/// A catalog that cannot be reached is not the same answer as a release that
/// does not fit, and only one of them is a reason to change anything.
fn resolution_block(error: &CoreError) -> LinkedTargetBlock {
    match error {
        CoreError::ModPlatform(
            ModPlatformError::Unreachable { .. } | ModPlatformError::ResponseInvalid { .. },
        ) => LinkedTargetBlock::ProviderUnavailable,
        _ => LinkedTargetBlock::ExactReleaseUnavailable,
    }
}

/// Why a server cannot take a resolution that would move one of its other mods.
///
/// The client's own rule, applied to what this server holds: a mod the server's
/// pack declared or a person chose is not moved because the release being
/// synced pins a different one.
fn unmovable_mod_block(
    recipe: &PackRecipe,
    resolved: &ModInstallPlan,
    root_project: &str,
) -> Option<LinkedTargetBlock> {
    crate::mutation::unmovable_replacement(recipe, resolved, root_project)
        .map(|_| LinkedTargetBlock::MovesAnotherMod)
}

/// The projects a set of planned removals names.
fn removals_of(provider: ModProvider, removes: &[PlannedFile]) -> Vec<ManagedProject> {
    removes
        .iter()
        .filter_map(|file| Some(ManagedProject::new(provider, file.project_id.clone()?)))
        .collect()
}

/// One entry a target would write, labeled with the project's own title.
fn planned_from_entry(entry: &PackFileRecipe, plan: &ModInstallPlan) -> PlannedFile {
    let project_id = entry
        .identity
        .as_ref()
        .and_then(|identity| identity.project_id.clone());
    let name = project_id
        .as_deref()
        .and_then(|id| {
            plan.all_mods()
                .into_iter()
                .find(|planned| planned.version.project_id == id)
                .map(|planned| planned.project.title.clone())
        })
        .unwrap_or_else(|| entry.display_name());
    let replaces_version_id = plan
        .replacements
        .iter()
        .find(|replacement| Some(replacement.project_id.as_str()) == project_id.as_deref())
        .map(|replacement| replacement.from.clone());
    PlannedFile {
        logical_path: entry.logical_path.clone(),
        name,
        project_id,
        version_id: entry
            .identity
            .as_ref()
            .and_then(|identity| identity.version_id.clone()),
        replaces_version_id,
        origin: entry.origin,
    }
}

/// The catalog request one install names.
///
/// One builder for planning and for applying, so the two cannot disagree about
/// what was asked for.
fn install_request(
    provider: ModProvider,
    project: &str,
    version: Option<&str>,
) -> ModInstallRequest {
    let request = ModInstallRequest::new(project.to_owned()).from_provider(provider);
    match version {
        Some(version) => request.at_version(version.to_owned()),
        None => request,
    }
}

/// The release choice an update names: the pinned release, or the newest that
/// fits the client.
///
/// One builder for planning and for applying, so the two cannot disagree about
/// what was asked for.
fn update_choice(version: Option<&str>) -> ModVersionChoice {
    version.map_or(ModVersionChoice::NewestCompatible, |version| {
        ModVersionChoice::Exact(version.to_owned())
    })
}

/// The root an install plan names.
fn root_of_install(plan: &ModInstallPlan) -> LinkedModRoot {
    LinkedModRoot {
        provider: plan.provider,
        project_id: plan.root.version.project_id.clone(),
        name: display_name(&plan.root.project, &plan.root.version.file.file_name),
        version_id: Some(plan.root.version.id.clone()),
        version_number: Some(plan.root.version.version_number.clone()),
        server_side: side_requirement(plan.root.server_side()),
    }
}

/// The root a removal plan names.
///
/// A removal needs no release and asks the catalog for nothing: the server's
/// own record is what proves ownership, so this stays usable offline.
fn root_of_removal(plan: &ModMutationPlan) -> LinkedModRoot {
    LinkedModRoot {
        // The plan's own record of where the mod came from. A removal asks no
        // catalog anything, but the linked half still has to name the right one
        // when it looks for the same project on a server.
        provider: plan.provider.unwrap_or(ModProvider::Modrinth),
        project_id: plan.project_id.clone().unwrap_or_default(),
        name: plan.name.clone(),
        version_id: None,
        version_number: None,
        // Support declarations decide whether a server is *offered* an install.
        // A removal is decided by proven ownership instead, so nothing here
        // claims to know what the project says.
        server_side: SideRequirement::Unknown,
    }
}

/// The project's title, or the fallback the caller supplied.
fn display_name(project: &ModProject, fallback: &str) -> String {
    if project.title.is_empty() {
        fallback.to_owned()
    } else {
        project.title.clone()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::io::Write as _;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use ephervex_model::{ModOrigin, ServerInstallation, ServerLaunch, ServerRelativePath};
    use ephervex_pack::SourceStore;
    use ephervex_storage::{NewServer, Paths};
    use serde_json::{Value, json};
    use sha1::{Digest as _, Sha1};
    use sha2::Sha512;
    use tempfile::TempDir;
    use wiremock::matchers::{method, path as route, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    pub(crate) const MINECRAFT: &str = "1.20.1";
    /// A release a linked server may have been moved to independently.
    pub(crate) const OTHER_MINECRAFT: &str = "1.20.2";
    pub(crate) const LOADER: &str = "neoforge";
    pub(crate) const LOADER_BUILD: &str = "47.1.106";

    // -- the catalog every test runs against -------------------------------

    /// The bytes standing in for one release's jar.
    ///
    /// A `DUP` project's release is a real jar declaring a NeoForge mod id, the
    /// project id in lower case, so that a second copy of it is recognizable.
    fn jar(version_id: &str) -> Vec<u8> {
        let project = version_id
            .rsplit_once('V')
            .map_or(version_id, |(project, _)| project);
        if !project.starts_with("DUP") {
            return format!("a fixture jar standing in for {version_id}").into_bytes();
        }
        let mut bytes = Vec::new();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        let options =
            zip::write::SimpleFileOptions::default().last_modified_time(zip::DateTime::default());
        zip.start_file("META-INF/neoforge.mods.toml", options)
            .expect("entry");
        write!(
            zip,
            "[[mods]]\nmodId=\"{}\"\nversion=\"{version_id}\"\n",
            project.to_ascii_lowercase()
        )
        .expect("write");
        zip.finish().expect("finish");
        bytes
    }

    fn sha1_of(bytes: &[u8]) -> String {
        let mut hasher = Sha1::new();
        hasher.update(bytes);
        hex::encode(hasher.finalize())
    }

    fn sha512_of(bytes: &[u8]) -> String {
        let mut hasher = Sha512::new();
        hasher.update(bytes);
        hex::encode(hasher.finalize())
    }

    fn project_json(id: &str, title: &str, client: &str, server: &str) -> Value {
        json!({
            "id": id,
            "slug": id.to_ascii_lowercase(),
            "title": title,
            "description": "a fixture project",
            "project_type": "mod",
            "client_side": client,
            "server_side": server,
            "icon_url": null,
        })
    }

    /// One release, published `minutes` after the fixture epoch so that
    /// "newest" is an explicit fact rather than an accident of ordering.
    fn version_json(
        base: &str,
        id: &str,
        project: &str,
        game_versions: &[&str],
        requires: &[&str],
        minutes: u32,
    ) -> Value {
        let body = jar(id);
        json!({
            "id": id,
            "project_id": project,
            "name": format!("{project} {id}"),
            "version_number": id,
            "version_type": "release",
            "game_versions": game_versions,
            "loaders": [LOADER],
            "date_published": format!("2026-01-01T00:{minutes:02}:00Z"),
            "files": [{
                "hashes": {"sha1": sha1_of(&body), "sha512": sha512_of(&body)},
                "url": format!("{base}/files/{id}.jar"),
                "filename": format!("{}-{id}.jar", project.to_ascii_lowercase()),
                "primary": true,
                "size": body.len(),
            }],
            "dependencies": requires
                .iter()
                .map(|id| json!({"project_id": id, "dependency_type": "required"}))
                .collect::<Vec<_>>(),
        })
    }

    /// Gives a release its own `environment` declaration.
    fn declaring_environment(mut version: Value, environment: &str) -> Value {
        version["environment"] = json!(environment);
        version
    }

    /// Adds a requirement on one exact release of a project.
    fn pinning(mut version: Value, project: &str, release: &str) -> Value {
        version["dependencies"]
            .as_array_mut()
            .expect("a dependency list")
            .push(json!({
                "project_id": project,
                "version_id": release,
                "dependency_type": "required",
            }));
        version
    }

    /// Every project and release the tests below draw on.
    ///
    /// `ROOTV3` exists only on the other Minecraft release and is the newest of
    /// them all, which is what makes "the server picked its own newest" a
    /// visible mistake rather than an indistinguishable coincidence.
    fn fixtures(base: &str) -> (Vec<Value>, Vec<Value>) {
        let (duplicated_projects, duplicated_versions) = duplicated_fixtures(base);
        let mut projects = vec![
            project_json("ROOTPROJ", "Root Mod", "required", "required"),
            project_json("LIBPROJ", "Server Library", "required", "required"),
            project_json("CLIENTLIB", "Client Library", "required", "unsupported"),
            project_json("CLIENTMOD", "Client Mod", "required", "unsupported"),
            project_json("OPTPROJ", "Optional Server Mod", "required", "optional"),
            project_json("UNKPROJ", "Undeclared Mod", "required", "unknown"),
            project_json("SECONDPROJ", "Second Root", "required", "required"),
            project_json("MOVEPROJ", "Moving Mod", "required", "required"),
            project_json("NEWLIB", "Moving Library", "required", "required"),
            project_json("PINNER", "Release Pinner", "required", "required"),
            project_json("SHARER", "Library Sharer", "required", "required"),
            project_json("RELDECLPROJ", "Release Declared", "required", "required"),
            project_json("NEEDSUNK", "Needs Undeclared", "required", "required"),
            project_json("SERVERONLY", "Server Only", "unsupported", "required"),
            project_json("LATERUNK", "Later Undeclared", "required", "required"),
        ];
        let mut versions = vec![
            version_json(base, "ROOTV1", "ROOTPROJ", &[MINECRAFT], &["CLIENTLIB"], 0),
            version_json(
                base,
                "ROOTV2",
                "ROOTPROJ",
                &[MINECRAFT],
                &["CLIENTLIB", "LIBPROJ"],
                10,
            ),
            version_json(base, "ROOTV3", "ROOTPROJ", &[OTHER_MINECRAFT], &[], 20),
            version_json(base, "LIBV1", "LIBPROJ", &[MINECRAFT], &[], 0),
            version_json(base, "CLIENTLIBV1", "CLIENTLIB", &[MINECRAFT], &[], 0),
            version_json(base, "CLIENTMODV1", "CLIENTMOD", &[MINECRAFT], &[], 0),
            declaring_environment(
                version_json(base, "RELDECLV1", "RELDECLPROJ", &[MINECRAFT], &[], 0),
                "client_only",
            ),
            version_json(base, "OPTV1", "OPTPROJ", &[MINECRAFT], &[], 0),
            version_json(base, "UNKV1", "UNKPROJ", &[MINECRAFT], &[], 0),
            version_json(
                base,
                "NEEDSUNKV1",
                "NEEDSUNK",
                &[MINECRAFT],
                &["UNKPROJ"],
                0,
            ),
            version_json(base, "SERVERONLYV1", "SERVERONLY", &[MINECRAFT], &[], 0),
            version_json(base, "LATERUNKV1", "LATERUNK", &[MINECRAFT], &[], 0),
            version_json(
                base,
                "LATERUNKV2",
                "LATERUNK",
                &[MINECRAFT],
                &["UNKPROJ"],
                10,
            ),
            version_json(
                base,
                "SECONDV1",
                "SECONDPROJ",
                &[MINECRAFT],
                &["LIBPROJ"],
                0,
            ),
            version_json(base, "MOVEV1", "MOVEPROJ", &[MINECRAFT], &[], 0),
            version_json(base, "MOVEV2", "MOVEPROJ", &[MINECRAFT], &["NEWLIB"], 10),
            pinning(
                version_json(base, "MOVEV3", "MOVEPROJ", &[MINECRAFT], &[], 30),
                "NEWLIB",
                "NEWV2",
            ),
            version_json(base, "NEWV1", "NEWLIB", &[MINECRAFT], &[], 0),
            version_json(base, "NEWV2", "NEWLIB", &[MINECRAFT], &[], 20),
            pinning(
                version_json(base, "PINNERV1", "PINNER", &[MINECRAFT], &[], 0),
                "NEWLIB",
                "NEWV1",
            ),
            version_json(base, "SHAREV1", "SHARER", &[MINECRAFT], &["NEWLIB"], 0),
        ];
        projects.extend(duplicated_projects);
        versions.extend(duplicated_versions);
        (projects, versions)
    }

    /// The `DUP` projects, whose releases are jars declaring a mod id, so that
    /// a second copy of one is recognizable.
    fn duplicated_fixtures(base: &str) -> (Vec<Value>, Vec<Value>) {
        let projects = vec![
            project_json("DUPLIB", "Duplicated Library", "required", "required"),
            project_json(
                "DUPROOT",
                "Needs Duplicated Library",
                "required",
                "required",
            ),
            project_json(
                "DUPUNK",
                "Undeclared Duplicated Library",
                "required",
                "unknown",
            ),
            project_json(
                "DUPUNKROOT",
                "Needs Undeclared Duplicated Library",
                "required",
                "required",
            ),
        ];
        let versions = vec![
            version_json(base, "DUPLIBV1", "DUPLIB", &[MINECRAFT], &[], 0),
            version_json(base, "DUPROOTV0", "DUPROOT", &[MINECRAFT], &[], 0),
            version_json(base, "DUPROOTV1", "DUPROOT", &[MINECRAFT], &["DUPLIB"], 5),
            version_json(base, "DUPUNKV1", "DUPUNK", &[MINECRAFT], &[], 0),
            version_json(base, "DUPUNKROOTV0", "DUPUNKROOT", &[MINECRAFT], &[], 0),
            version_json(
                base,
                "DUPUNKROOTV1",
                "DUPUNKROOT",
                &[MINECRAFT],
                &["DUPUNK"],
                5,
            ),
        ];
        (projects, versions)
    }

    /// A release the catalog has not published yet.
    ///
    /// Serving the project's release list through a responder rather than a
    /// fixed body is what lets one test act out the case a confirmation exists
    /// for: the catalog gaining a newer compatible release between the moment a
    /// plan was shown and the moment it is applied.
    #[derive(Debug, Clone)]
    struct LateRelease {
        published: Arc<AtomicBool>,
    }

    impl LateRelease {
        fn publish(&self) {
            self.published.store(true, Ordering::SeqCst);
        }
    }

    /// The release list one project answers with, before and after publication.
    struct PublishedReleases {
        before: Vec<Value>,
        after: Vec<Value>,
        published: Arc<AtomicBool>,
    }

    impl wiremock::Respond for PublishedReleases {
        fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
            let body = if self.published.load(Ordering::SeqCst) {
                &self.after
            } else {
                &self.before
            };
            ResponseTemplate::new(200).set_body_json(body)
        }
    }

    /// A loopback catalog serving the fixtures and their jars.
    async fn catalog() -> (MockServer, LateRelease) {
        let server = MockServer::start().await;
        let base = server.uri();
        let (projects, mut versions) = fixtures(&base);
        // Newer than every release of the root project, and compatible with the
        // client, so an unpinned resolution run after publication would take it.
        let late = version_json(
            &base,
            "ROOTV4",
            "ROOTPROJ",
            &[MINECRAFT],
            &["CLIENTLIB"],
            40,
        );
        let published = Arc::new(AtomicBool::new(false));

        for project in &projects {
            let id = project["id"].as_str().unwrap().to_owned();
            let owned: Vec<Value> = versions
                .iter()
                .filter(|version| version["project_id"] == id.as_str())
                .cloned()
                .collect();
            Mock::given(method("GET"))
                .and(route(format!("/project/{id}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(project.clone()))
                .mount(&server)
                .await;
            let mut after = owned.clone();
            if id == "ROOTPROJ" {
                after.push(late.clone());
            }
            Mock::given(method("GET"))
                .and(route(format!("/project/{id}/version")))
                .respond_with(PublishedReleases {
                    before: owned,
                    after,
                    published: Arc::clone(&published),
                })
                .mount(&server)
                .await;
        }

        // Reachable by exact id throughout, so a pin can always be resolved.
        versions.push(late);

        for version in &versions {
            let id = version["id"].as_str().unwrap().to_owned();
            // Answered per exact id: a batch that returned everything would let
            // a pinned lookup take whichever release happened to come first.
            Mock::given(method("GET"))
                .and(route("/versions"))
                .and(query_param("ids", format!("[\"{id}\"]")))
                .respond_with(ResponseTemplate::new(200).set_body_json(vec![version.clone()]))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(route(format!("/files/{id}.jar")))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(jar(&id)))
                .mount(&server)
                .await;
        }

        Mock::given(method("GET"))
            .and(route("/projects"))
            .respond_with(ResponseTemplate::new(200).set_body_json(projects))
            .mount(&server)
            .await;
        (server, LateRelease { published })
    }

    // -- an application with a client and its linked servers ---------------

    pub(crate) struct World {
        _base: TempDir,
        pub(crate) catalog: MockServer,
        /// Publishes the release the catalog has been holding back.
        late: LateRelease,
        pub(crate) app: App,
        pub(crate) client: InstanceId,
    }

    impl World {
        /// A linked server, installed and stopped, holding a copy of the
        /// client's desired state exactly as reconstruction leaves it.
        pub(crate) fn link_server(&self, name: &str, minecraft: &str) -> ServerId {
            let mut record = self
                .app
                .registry_for_services()
                .prepare_server(NewServer::linked(name, self.client))
                .expect("prepare");
            record.minecraft_version = minecraft.to_owned();
            record.installation = ServerInstallation::Installed {
                launch: ServerLaunch::Jar {
                    path: ServerRelativePath::new("server.jar").expect("launch path"),
                },
            };

            let staging = record.root.with_extension("staging");
            let game = ephervex_storage::metadata::server_game_dir(&staging);
            std::fs::create_dir_all(game.join("mods")).expect("mods dir");
            let mut recipe = self
                .app
                .pack_recipe(self.client)
                .expect("recipe")
                .expect("an imported client has one");
            recipe.minecraft_version = minecraft.to_owned();
            SourceStore::new(ephervex_storage::metadata::source_dir(&staging))
                .write_recipe(&recipe)
                .expect("server recipe");
            self.app
                .registry_for_services()
                .publish_staged_server(&record, &staging)
                .expect("publish");
            record.id
        }

        pub(crate) fn server_root(&self, server: ServerId) -> PathBuf {
            self.app.server(server).expect("server").root
        }

        pub(crate) fn server_recipe(&self, server: ServerId) -> PackRecipe {
            SourceStore::new(ephervex_storage::metadata::source_dir(
                &self.server_root(server),
            ))
            .read_recipe()
            .expect("server recipe")
        }

        pub(crate) fn server_jars(&self, server: ServerId) -> Vec<String> {
            jars_in(&ephervex_storage::metadata::server_game_dir(
                &self.server_root(server),
            ))
        }

        pub(crate) fn client_jars(&self) -> Vec<String> {
            let root = self.app.client(self.client).expect("client").root;
            jars_in(&ephervex_storage::metadata::client_game_dir(&root))
        }

        /// Forgets every cached catalog document.
        ///
        /// Release lists are cached for `DEFAULT_METADATA_TTL`, so without this
        /// a second resolution inside one test would be answered from disk and
        /// could not see a release published in the meantime. Dropping the
        /// store is what a plan and an apply separated by more than the TTL —
        /// or by a restart — actually look like.
        fn forget_cached_catalog(&self) {
            let metadata = self.app.paths().cache_dir().join("metadata");
            if metadata.exists() {
                std::fs::remove_dir_all(&metadata).expect("clear the metadata cache");
            }
        }

        /// Marks a server as running by leaving the evidence a supervisor would.
        pub(crate) fn mark_running(&self, server: ServerId) {
            let root = self.server_root(server);
            let evidence = ephervex_server::RuntimeEvidence::for_current_supervisor()
                .expect("runtime evidence");
            let path = ephervex_server::runtime_path(&root);
            std::fs::create_dir_all(path.parent().expect("metadata dir")).expect("metadata dir");
            std::fs::write(&path, serde_json::to_vec(&evidence).expect("evidence")).expect("write");
        }
    }

    pub(crate) fn jars_in(game_dir: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(game_dir.join("mods")) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A pack with no files, so importing it contacts nothing.
    fn mrpack(path: &Path) {
        let file = std::fs::File::create(path).expect("create archive");
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer
            .start_file("modrinth.index.json", options)
            .expect("start index");
        writer
            .write_all(
                format!(
                    r#"{{"formatVersion":1,"game":"minecraft","versionId":"1.0.0",
                        "name":"Reproduction Pack","files":[],
                        "dependencies":{{"minecraft":"{MINECRAFT}","{LOADER}":"{LOADER_BUILD}"}}}}"#
                )
                .as_bytes(),
            )
            .expect("write index");
        writer.finish().expect("finish archive");
    }

    pub(crate) async fn world() -> World {
        let (catalog, late) = catalog().await;
        let base = tempfile::tempdir().expect("temp dir");

        let archive_dir = tempfile::tempdir().expect("temp dir");
        let archive = archive_dir.path().join("pack.mrpack");
        mrpack(&archive);

        let mut app = App::open_at(Paths::rooted_at(base.path())).expect("app opens");
        app.use_loopback_catalog(&catalog.uri())
            .expect("loopback catalog");
        let imported = app
            .import_pack(
                &crate::import::ImportRequest::new(&archive),
                &OperationReporter::silent("test-import"),
                &CancellationToken::new(),
            )
            .await
            .expect("import");

        World {
            client: imported.record.id,
            app,
            late,
            _base: base,
            catalog,
        }
    }

    pub(crate) fn silent() -> OperationReporter {
        OperationReporter::silent("linked-mod-test")
    }

    /// Where the fixture releases land in `mods/`.
    const ROOT_V1: &str = "mods/rootproj-ROOTV1.jar";
    const ROOT_V2: &str = "mods/rootproj-ROOTV2.jar";

    /// A browser install: the newest release that fits the client.
    fn install(project: &str) -> LinkedModRequest {
        LinkedModRequest::Install {
            provider: ModProvider::Modrinth,
            project: project.to_owned(),
            version: None,
        }
    }

    /// The same install as a confirmation carries it, pinned to the release the
    /// plan resolved.
    fn confirmed(plan: &LinkedModPlan) -> LinkedModRequest {
        LinkedModRequest::Install {
            provider: ModProvider::Modrinth,
            project: plan.root.project_id.clone(),
            version: plan.root.version_id.clone(),
        }
    }

    /// An install pinned to an exact release by the caller.
    fn pinned(project: &str, version: &str) -> LinkedModRequest {
        LinkedModRequest::Install {
            provider: ModProvider::Modrinth,
            project: project.to_owned(),
            version: Some(version.to_owned()),
        }
    }

    fn change(target: &str, version: &str) -> LinkedModRequest {
        LinkedModRequest::ChangeVersion {
            target: PathBuf::from(target),
            version: version.to_owned(),
        }
    }

    fn update(target: &str) -> LinkedModRequest {
        LinkedModRequest::Update {
            target: PathBuf::from(target),
            version: None,
        }
    }

    /// The same update as a confirmation carries it, pinned to the release the
    /// plan resolved.
    fn confirmed_update(target: &str, plan: &LinkedModPlan) -> LinkedModRequest {
        LinkedModRequest::Update {
            target: PathBuf::from(target),
            version: plan.root.version_id.clone(),
        }
    }

    fn remove(target: &str) -> LinkedModRequest {
        LinkedModRequest::Remove {
            target: PathBuf::from(target),
        }
    }

    fn target(plan: &LinkedModPlan, server: ServerId) -> &LinkedTargetPlan {
        plan.targets
            .iter()
            .find(|target| target.server == server)
            .expect("a target for this server")
    }

    /// The release a desired state records for the root project.
    fn installed_version(recipe: Option<&PackRecipe>) -> Option<String> {
        recipe?
            .managed_project(ModProvider::Modrinth, "ROOTPROJ")?
            .identity
            .as_ref()?
            .version_id
            .clone()
    }

    fn result_for(outcome: &LinkedModOutcome, server: ServerId) -> &LinkedTargetResult {
        &outcome
            .targets
            .iter()
            .find(|target| target.server == server)
            .expect("a result for this server")
            .result
    }

    async fn plan(world: &World, request: &LinkedModRequest) -> LinkedModPlan {
        world
            .app
            .plan_linked_mod_operation(world.client, request, &silent(), &CancellationToken::new())
            .await
            .expect("plan")
    }

    async fn apply(
        world: &World,
        request: &LinkedModRequest,
        servers: &[ServerId],
    ) -> LinkedModOutcome {
        world
            .app
            .apply_linked_mod_operation(
                world.client,
                request,
                servers,
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("apply")
    }

    // -- side semantics ----------------------------------------------------

    #[tokio::test]
    async fn a_client_only_mod_is_never_offered_to_a_linked_server() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        let plan = plan(&world, &install("CLIENTMOD")).await;

        assert_eq!(plan.root.server_side, SideRequirement::Unsupported);
        assert_eq!(
            target(&plan, server).state,
            LinkedTargetState::Blocked(LinkedTargetBlock::ServerUnsupported)
        );
        assert!(plan.actionable_targets().next().is_none());
        assert!(
            !plan.has_relevant_targets(),
            "a decision nobody can act on is not a decision to put in front of a user"
        );
    }

    #[tokio::test]
    async fn a_release_declared_client_only_is_not_offered_though_its_project_requires_the_server()
    {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        let plan = plan(&world, &install("RELDECLPROJ")).await;

        assert_eq!(plan.root.server_side, SideRequirement::Unsupported);
        assert_eq!(
            target(&plan, server).state,
            LinkedTargetState::Blocked(LinkedTargetBlock::ServerUnsupported)
        );
        assert!(plan.default_selection().is_empty());
    }

    #[tokio::test]
    async fn a_server_required_mod_is_offered_and_starts_selected() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        let plan = plan(&world, &install("ROOTPROJ")).await;

        let target = target(&plan, server);
        assert_eq!(target.state, LinkedTargetState::WillInstall);
        assert!(target.selected_by_default);
        assert_eq!(plan.default_selection(), vec![server]);
    }

    #[tokio::test]
    async fn optional_and_undeclared_server_support_are_offered_without_being_assumed() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        for (project, declared) in [
            ("OPTPROJ", SideRequirement::Optional),
            ("UNKPROJ", SideRequirement::Unknown),
        ] {
            let plan = plan(&world, &install(project)).await;
            assert_eq!(plan.root.server_side, declared, "{project}");
            let target = target(&plan, server);
            assert_eq!(
                target.state,
                LinkedTargetState::WillInstall,
                "{project} can be installed there"
            );
            assert!(
                !target.selected_by_default,
                "{project}: neither an author's `optional` nor their silence is a reason to \
                 write to a server nobody asked about"
            );
            assert!(plan.default_selection().is_empty(), "{project}");
        }
    }

    // -- the exact root release --------------------------------------------

    #[tokio::test]
    async fn a_selected_server_receives_the_exact_release_the_client_installed() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        let outcome = apply(&world, &install("ROOTPROJ"), &[server]).await;

        assert!(result_for(&outcome, server).succeeded());
        let recipe = world.server_recipe(server);
        let root = recipe
            .managed_project(ModProvider::Modrinth, "ROOTPROJ")
            .expect("the server records the synced root");
        assert_eq!(
            root.identity
                .as_ref()
                .and_then(|it| it.version_id.as_deref()),
            Some("ROOTV2"),
            "the release the client resolved is the release the server got"
        );
        assert_eq!(
            root.origin,
            ModOrigin::UserSelected,
            "a mod synced after reconstruction is an explicit choice, not pack history"
        );
        assert_eq!(
            world.server_jars(server),
            vec![
                "libproj-LIBV1.jar".to_owned(),
                "rootproj-ROOTV2.jar".to_owned()
            ],
            "the server takes the root and its server-side dependency and nothing else"
        );
        assert!(
            world
                .client_jars()
                .contains(&"clientlib-CLIENTLIBV1.jar".to_owned()),
            "the client keeps the dependency the server cannot run"
        );
        assert!(
            recipe
                .managed_project(ModProvider::Modrinth, "CLIENTLIB")
                .is_none(),
            "a dependency declared unsupported on servers is not recorded on one"
        );
    }

    #[tokio::test]
    async fn a_server_on_another_release_is_refused_without_being_offered_a_substitute() {
        let world = world().await;
        let compatible = world.link_server("Reproduction Server", MINECRAFT);
        let stale = world.link_server("Old Server", OTHER_MINECRAFT);

        let plan = plan(&world, &install("ROOTPROJ")).await;

        assert_eq!(
            target(&plan, compatible).state,
            LinkedTargetState::WillInstall
        );
        assert!(matches!(
            target(&plan, stale).state,
            LinkedTargetState::Blocked(LinkedTargetBlock::IncompatibleMinecraft { .. })
        ));
        assert_eq!(
            plan.default_selection(),
            vec![compatible],
            "one server that cannot take the release does not stop the one that can"
        );
    }

    #[tokio::test]
    async fn the_clients_update_candidate_is_the_only_release_a_server_is_offered() {
        let world = world().await;
        // Newer than everything and only on the other Minecraft release, so a
        // server choosing for itself would take it.
        let stale = world.link_server("Old Server", OTHER_MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[]).await;
        apply(&world, &change(ROOT_V2, "ROOTV1"), &[]).await;

        let plan = plan(&world, &update(ROOT_V1)).await;

        assert_eq!(
            plan.root.version_id.as_deref(),
            Some("ROOTV2"),
            "the update candidate is the newest release that fits the client"
        );
        assert!(
            matches!(
                target(&plan, stale).state,
                LinkedTargetState::Blocked(LinkedTargetBlock::IncompatibleMinecraft { .. })
            ),
            "the server is refused rather than given ROOTV3, which is newer and does fit it"
        );
    }

    #[tokio::test]
    async fn an_exact_version_change_moves_the_server_to_the_same_release() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;

        let plan = plan(&world, &change(ROOT_V2, "ROOTV1")).await;
        assert_eq!(
            target(&plan, server).state,
            LinkedTargetState::WillChangeVersion {
                from: "ROOTV2".to_owned(),
                to: "ROOTV1".to_owned(),
            }
        );
        assert!(
            target(&plan, server).selected_by_default,
            "a server that already manages this root stays in step by default"
        );

        let outcome = apply(&world, &change(ROOT_V2, "ROOTV1"), &[server]).await;

        assert!(result_for(&outcome, server).succeeded());
        assert_eq!(
            world.server_jars(server),
            vec!["rootproj-ROOTV1.jar".to_owned()],
            "the downgrade took the dependency the older release no longer needs"
        );
        assert!(
            world
                .server_recipe(server)
                .managed_project(ModProvider::Modrinth, "LIBPROJ")
                .is_none()
        );
    }

    // -- removal -----------------------------------------------------------

    #[tokio::test]
    async fn removing_a_synced_root_collects_its_orphan_and_leaves_everything_else() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;

        let mods =
            ephervex_storage::metadata::server_game_dir(&world.server_root(server)).join("mods");
        std::fs::write(mods.join("local-debug-build.jar"), b"jar").expect("write jar");

        let plan = plan(&world, &remove(ROOT_V2)).await;
        let target = target(&plan, server);
        assert_eq!(target.state, LinkedTargetState::WillRemove);
        assert!(target.selected_by_default);
        let collected: Vec<&str> = target
            .collected_dependencies()
            .map(|file| file.project_id.as_deref().unwrap_or_default())
            .collect();
        assert_eq!(collected, vec!["LIBPROJ"]);

        let outcome = apply(&world, &remove(ROOT_V2), &[server]).await;

        assert!(result_for(&outcome, server).succeeded());
        assert_eq!(
            world.server_jars(server),
            vec!["local-debug-build.jar".to_owned()],
            "a jar Ephervex never recorded is not something a provider operation can reach"
        );
        assert!(world.server_recipe(server).managed_mods().is_empty());
    }

    #[tokio::test]
    async fn a_server_that_never_received_the_root_gains_no_removal_target() {
        let world = world().await;
        let synced = world.link_server("Reproduction Server", MINECRAFT);
        // Linked before the install, so its own desired state never records the
        // root. A server built afterwards would have reconstructed it.
        let untouched = world.link_server("Second Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[synced]).await;

        let plan = plan(&world, &remove(ROOT_V2)).await;

        assert_eq!(target(&plan, synced).state, LinkedTargetState::WillRemove);
        assert_eq!(
            target(&plan, untouched).state,
            LinkedTargetState::NotPresent,
            "durable ownership is what proves the relationship, not a shared file name"
        );
        assert_eq!(plan.default_selection(), vec![synced]);
    }

    #[tokio::test]
    async fn a_server_the_pack_owns_this_mod_on_is_refused() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        // The server's pack declares the project, as an import would have.
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(
            &world.server_root(server),
        ));
        let mut recipe = store.read_recipe().expect("recipe");
        recipe.files.push(PackFileRecipe {
            logical_path: PathBuf::from("mods/from-the-pack.jar"),
            hashes: Vec::new(),
            downloads: Vec::new(),
            size: None,
            client: SideRequirement::Required,
            server: SideRequirement::Required,
            selected: None,
            origin: ModOrigin::PackDeclared,
            identity: Some(ephervex_pack::ProviderFileIdentity {
                provider: Some(ModProvider::Modrinth),
                project_id: Some("ROOTPROJ".to_owned()),
                version_id: Some("ROOTV1".to_owned()),
                file_id: None,
            }),
            original_identity: None,
            installed_despite_unsupported: None,
            relations: None,
        });
        store.write_recipe(&recipe).expect("write recipe");

        let plan = plan(&world, &install("ROOTPROJ")).await;

        assert_eq!(
            target(&plan, server).state,
            LinkedTargetState::Blocked(LinkedTargetBlock::PackOwned),
            "pack-owned content is reconstructed, never independently mutated"
        );
    }

    /// The server's pack declares the root project, as an import would have.
    fn declare_root_in_the_servers_pack(world: &World, server: ServerId) {
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(
            &world.server_root(server),
        ));
        let mut recipe = store.read_recipe().expect("recipe");
        recipe.files.push(PackFileRecipe {
            logical_path: PathBuf::from("mods/from-the-pack.jar"),
            hashes: Vec::new(),
            downloads: Vec::new(),
            size: None,
            client: SideRequirement::Required,
            server: SideRequirement::Required,
            selected: None,
            origin: ModOrigin::PackDeclared,
            identity: Some(ephervex_pack::ProviderFileIdentity {
                provider: Some(ModProvider::Modrinth),
                project_id: Some("ROOTPROJ".to_owned()),
                version_id: Some("ROOTV1".to_owned()),
                file_id: None,
            }),
            original_identity: None,
            installed_despite_unsupported: None,
            relations: None,
        });
        store.write_recipe(&recipe).expect("write recipe");
    }

    /// A linked server exists to reproduce one instance. An instance allowed to
    /// move a pack mod's version, beside a server refusing the same move, is
    /// the pair disagreeing about the pack they share.
    #[tokio::test]
    async fn the_clients_pack_mod_opt_in_reaches_the_servers_linked_to_it() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        declare_root_in_the_servers_pack(&world, server);

        world
            .app
            .set_allow_pack_mod_version_changes(world.client, true)
            .expect("opt in");

        let plan = plan(&world, &install("ROOTPROJ")).await;
        assert_ne!(
            target(&plan, server).state,
            LinkedTargetState::Blocked(LinkedTargetBlock::PackOwned),
            "the instance said its pack's mods may move, and this is its server"
        );
    }

    #[tokio::test]
    async fn the_clients_committed_opt_in_reaches_its_servers_while_the_index_row_lags() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        declare_root_in_the_servers_pack(&world, server);
        world
            .app
            .commit_client_without_index_for_test(world.client, |committed| {
                committed.allow_pack_mod_version_changes = true;
            })
            .expect("commit");
        assert!(
            !world
                .app
                .client(world.client)
                .expect("row")
                .allow_pack_mod_version_changes
        );

        let plan = plan(&world, &install("ROOTPROJ")).await;

        assert_ne!(
            target(&plan, server).state,
            LinkedTargetState::Blocked(LinkedTargetBlock::PackOwned),
        );
    }

    // -- runtime and stale targets -----------------------------------------

    /// A server's mods directory is read when the server starts, so writing
    /// into it while one runs changes what the next start loads and nothing
    /// else. Refusing instead only moved the work to after a stop.
    #[tokio::test]
    async fn a_running_server_receives_the_change_its_next_start_will_load() {
        let world = world().await;
        let server = world.link_server("Running Server", MINECRAFT);
        world.mark_running(server);

        let plan = plan(&world, &install("ROOTPROJ")).await;
        assert_eq!(target(&plan, server).state, LinkedTargetState::WillInstall);

        let outcome = apply(&world, &install("ROOTPROJ"), &[server]).await;

        assert!(matches!(
            result_for(&outcome, server),
            LinkedTargetResult::Applied(_)
        ));
        assert!(
            !world.server_jars(server).is_empty(),
            "the jar has to reach the directory the next start reads"
        );
    }

    #[tokio::test]
    async fn a_target_unlinked_between_planning_and_applying_fails_safely() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        let plan = plan(&world, &install("ROOTPROJ")).await;
        assert_eq!(plan.default_selection(), vec![server]);

        let mut record = world.app.server(server).expect("server");
        record.linked_client_id = None;
        world
            .app
            .registry_for_services()
            .update_server_committed(&mut record)
            .expect("unlink");

        let outcome = apply(&world, &install("ROOTPROJ"), &[server]).await;

        assert!(matches!(
            result_for(&outcome, server),
            LinkedTargetResult::Skipped(LinkedTargetState::Blocked(
                LinkedTargetBlock::NoLongerLinked
            ))
        ));
        assert!(world.server_jars(server).is_empty());
    }

    // -- the release a confirmation named ----------------------------------

    #[tokio::test]
    async fn a_confirmed_install_applies_the_release_it_confirmed() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        // What the user is shown, and what they agree to.
        let confirmation = plan(&world, &install("ROOTPROJ")).await;
        assert_eq!(confirmation.root.version_id.as_deref(), Some("ROOTV2"));
        assert_eq!(
            target(&confirmation, server).state,
            LinkedTargetState::WillInstall
        );

        // The catalog moves on while the confirmation is open.
        world.late.publish();
        world.forget_cached_catalog();
        assert_eq!(
            plan(&world, &install("ROOTPROJ"))
                .await
                .root
                .version_id
                .as_deref(),
            Some("ROOTV4"),
            "an unpinned resolution now takes the new release, which is exactly what \
             applying the confirmation must not do"
        );
        world.forget_cached_catalog();

        let outcome = apply(&world, &confirmed(&confirmation), &[server]).await;

        assert!(result_for(&outcome, server).succeeded());
        assert_eq!(
            outcome.root.version_id.as_deref(),
            Some("ROOTV2"),
            "the operation is about the release the user confirmed"
        );
        assert_eq!(
            installed_version(
                world
                    .app
                    .pack_recipe(world.client)
                    .expect("recipe")
                    .as_ref()
            ),
            Some("ROOTV2".to_owned()),
            "the client got what the confirmation said, not what the catalog now prefers"
        );
        assert_eq!(
            installed_version(Some(&world.server_recipe(server))),
            Some("ROOTV2".to_owned()),
            "and every selected server was evaluated against that same exact release"
        );
        assert_eq!(
            world.server_jars(server),
            vec![
                "libproj-LIBV1.jar".to_owned(),
                "rootproj-ROOTV2.jar".to_owned()
            ]
        );
    }

    #[tokio::test]
    async fn a_confirmed_update_applies_the_release_it_confirmed() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;
        apply(&world, &change(ROOT_V2, "ROOTV1"), &[server]).await;

        let confirmation = plan(&world, &update(ROOT_V1)).await;
        assert_eq!(confirmation.root.version_id.as_deref(), Some("ROOTV2"));
        assert_eq!(
            target(&confirmation, server).state,
            LinkedTargetState::WillChangeVersion {
                from: "ROOTV1".to_owned(),
                to: "ROOTV2".to_owned(),
            }
        );

        world.late.publish();
        world.forget_cached_catalog();
        assert_eq!(
            plan(&world, &update(ROOT_V1))
                .await
                .root
                .version_id
                .as_deref(),
            Some("ROOTV4"),
            "an unpinned update now takes the new release, which is exactly what \
             applying the confirmation must not do"
        );
        world.forget_cached_catalog();

        let outcome = apply(&world, &confirmed_update(ROOT_V1, &confirmation), &[server]).await;

        assert!(result_for(&outcome, server).succeeded());
        assert_eq!(outcome.root.version_id.as_deref(), Some("ROOTV2"));
        assert_eq!(
            installed_version(
                world
                    .app
                    .pack_recipe(world.client)
                    .expect("recipe")
                    .as_ref()
            ),
            Some("ROOTV2".to_owned()),
            "the client got what the confirmation said, not what the catalog now prefers"
        );
        assert_eq!(
            installed_version(Some(&world.server_recipe(server))),
            Some("ROOTV2".to_owned()),
            "and so did every selected server"
        );
    }

    #[tokio::test]
    async fn a_confirmed_update_to_a_release_that_no_longer_fits_fails_instead_of_substituting() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;
        apply(&world, &change(ROOT_V2, "ROOTV1"), &[server]).await;

        // A release of the same project that this client cannot run, standing
        // in for one withdrawn between the confirmation and the apply.
        let error = world
            .app
            .apply_linked_mod_operation(
                world.client,
                &LinkedModRequest::Update {
                    target: PathBuf::from(ROOT_V1),
                    version: Some("ROOTV3".to_owned()),
                },
                &[server],
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect_err("a release that does not fit is refused");

        assert!(
            matches!(
                error,
                CoreError::ModPlatform(ModPlatformError::IncompatibleSelectedVersion { .. })
            ),
            "the refusal names the release rather than updating to a near miss: {error}"
        );
        assert_eq!(
            installed_version(
                world
                    .app
                    .pack_recipe(world.client)
                    .expect("recipe")
                    .as_ref()
            ),
            Some("ROOTV1".to_owned())
        );
    }

    #[tokio::test]
    async fn a_confirmed_release_that_no_longer_fits_fails_instead_of_substituting() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        // A release of the same project that this client cannot run. Standing
        // in for one withdrawn or invalidated between the confirmation and the
        // apply: the answer is the same either way.
        let error = world
            .app
            .apply_linked_mod_operation(
                world.client,
                &pinned("ROOTPROJ", "ROOTV3"),
                &[server],
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect_err("a release that does not fit is refused");

        assert!(
            matches!(
                error,
                CoreError::ModPlatform(ModPlatformError::IncompatibleSelectedVersion { .. })
            ),
            "the refusal names the release, rather than the operation finding a near miss: \
             {error}"
        );
        assert!(
            world.client_jars().is_empty(),
            "nothing was installed on the way to refusing"
        );
        assert!(world.server_jars(server).is_empty());
    }

    // -- several targets ---------------------------------------------------

    #[tokio::test]
    async fn each_target_keeps_its_own_result_and_a_partial_outcome_says_so() {
        let world = world().await;
        let applied = world.link_server("Reproduction Server", MINECRAFT);
        let stale = world.link_server("Old Server", OTHER_MINECRAFT);
        let unselected = world.link_server("Second Server", MINECRAFT);

        let outcome = apply(&world, &install("ROOTPROJ"), &[applied, stale]).await;

        assert!(result_for(&outcome, applied).succeeded());
        assert!(!result_for(&outcome, stale).succeeded());
        assert!(
            outcome.is_partial(),
            "one target failing does not make the successful ones fail"
        );
        assert_eq!(outcome.succeeded().count(), 1);
        assert_eq!(
            outcome.targets.len(),
            2,
            "results are keyed by the servers that were selected, by their own ids"
        );
        assert!(
            world.server_jars(unselected).is_empty(),
            "a linked server nobody selected is not touched"
        );
        assert!(!world.server_jars(applied).is_empty());
    }

    #[tokio::test]
    async fn a_server_in_an_isolation_session_is_refused_while_the_other_targets_proceed() {
        let world = world().await;
        let isolating = world.link_server("Isolated Server", MINECRAFT);
        let other = world.link_server("Other Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[isolating, other]).await;
        world
            .app
            .begin_isolation(
                InstalledHost::Server(isolating),
                crate::IsolationRequest {
                    pinned: Vec::new(),
                    accept_unrecorded: true,
                    accept_missing: true,
                    accept_unknown: false,
                    linked_servers: Vec::new(),
                },
                &CancellationToken::new(),
            )
            .expect("the server starts a session");
        let before = world.server_recipe(isolating);

        let outcome = apply(&world, &remove(ROOT_V2), &[isolating, other]).await;

        let LinkedTargetResult::Failed(failure) = result_for(&outcome, isolating) else {
            panic!("the isolated server is refused");
        };
        assert_eq!(failure.message_id, "error-change-isolation-active");
        let refused = outcome
            .targets
            .iter()
            .find(|target| target.server == isolating)
            .expect("a result for the isolated server");
        assert_eq!(refused.name, "Isolated Server");
        assert_eq!(
            world.server_recipe(isolating).managed_mods(),
            before.managed_mods()
        );
        assert!(result_for(&outcome, other).succeeded());
        assert!(world.server_recipe(other).managed_mods().is_empty());
        assert!(matches!(outcome.client, ClientModOutcome::Mutated(_)));
    }

    #[tokio::test]
    async fn a_server_in_an_isolation_session_is_planned_as_blocked_and_never_preselected() {
        let world = world().await;
        let isolating = world.link_server("Isolated Server", MINECRAFT);
        let other = world.link_server("Other Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[isolating, other]).await;
        world
            .app
            .begin_isolation(
                InstalledHost::Server(isolating),
                crate::IsolationRequest {
                    pinned: Vec::new(),
                    accept_unrecorded: true,
                    accept_missing: true,
                    accept_unknown: false,
                    linked_servers: Vec::new(),
                },
                &CancellationToken::new(),
            )
            .expect("the server starts a session");

        let confirmation = plan(&world, &remove(ROOT_V2)).await;

        assert_eq!(
            target(&confirmation, isolating).state,
            LinkedTargetState::Blocked(LinkedTargetBlock::IsolationActive)
        );
        assert_eq!(
            target(&confirmation, other).state,
            LinkedTargetState::WillRemove
        );
        assert_eq!(confirmation.default_selection(), vec![other]);
    }

    #[tokio::test]
    async fn one_verified_artifact_serves_the_client_and_every_server() {
        let world = world().await;
        let first = world.link_server("Reproduction Server", MINECRAFT);
        let second = world.link_server("Second Server", MINECRAFT);

        let outcome = apply(&world, &install("ROOTPROJ"), &[first, second]).await;

        for server in [first, second] {
            let LinkedTargetResult::Applied(report) = result_for(&outcome, server) else {
                panic!("both servers take part");
            };
            assert_eq!(
                report.reused_from_cache, 2,
                "the root and its dependency come out of the shared verified cache the client                  filled, never out of the client's own mods directory"
            );
        }
    }

    #[tokio::test]
    async fn a_submitted_target_is_acted_on_once_however_often_it_is_named() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        let outcome = apply(&world, &install("ROOTPROJ"), &[server, server, server]).await;

        assert_eq!(
            outcome.targets.len(),
            1,
            "one directory cannot be mutated three times by one operation"
        );
        assert!(result_for(&outcome, server).succeeded());
    }

    // -- persistence -------------------------------------------------------

    #[tokio::test]
    async fn synced_ownership_and_pack_history_survive_a_reopen_and_stay_distinct() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        let store = SourceStore::new(ephervex_storage::metadata::source_dir(
            &world.server_root(server),
        ));
        let mut recipe = store.read_recipe().expect("recipe");
        recipe.files.push(PackFileRecipe {
            logical_path: PathBuf::from("mods/from-the-pack.jar"),
            hashes: Vec::new(),
            downloads: Vec::new(),
            size: None,
            client: SideRequirement::Required,
            server: SideRequirement::Required,
            selected: None,
            origin: ModOrigin::PackDeclared,
            identity: Some(ephervex_pack::ProviderFileIdentity {
                provider: Some(ModProvider::Modrinth),
                project_id: Some("OPTPROJ".to_owned()),
                version_id: Some("OPTV1".to_owned()),
                file_id: None,
            }),
            original_identity: None,
            installed_despite_unsupported: None,
            relations: None,
        });
        store.write_recipe(&recipe).expect("write recipe");

        apply(&world, &install("ROOTPROJ"), &[server]).await;

        // Read back through a fresh application, so nothing below is reading
        // state this test happened to leave in memory.
        let reopened = App::open_at(world.app.paths().clone()).expect("app reopens");
        let root = reopened.server(server).expect("server").root;
        let recipe = SourceStore::new(ephervex_storage::metadata::source_dir(&root))
            .read_recipe()
            .expect("recipe");

        let synced = recipe
            .managed_project(ModProvider::Modrinth, "ROOTPROJ")
            .expect("the synced root survives");
        assert_eq!(synced.origin, ModOrigin::UserSelected);
        assert_eq!(
            synced
                .identity
                .as_ref()
                .and_then(|it| it.version_id.as_deref()),
            Some("ROOTV2")
        );
        assert!(
            !synced.hashes.is_empty(),
            "the hashes that verify it are kept"
        );
        assert_eq!(synced.size, Some(jar("ROOTV2").len() as u64));

        assert_eq!(
            recipe
                .managed_project(ModProvider::Modrinth, "LIBPROJ")
                .expect("its dependency survives")
                .origin,
            ModOrigin::RequiredDependency,
            "a dependency installed for a synced root keeps saying so"
        );
        assert_eq!(
            recipe
                .managed_project(ModProvider::Modrinth, "OPTPROJ")
                .expect("the pack's own entry survives")
                .origin,
            ModOrigin::PackDeclared,
            "a later sync does not rewrite what the pack declared"
        );
    }

    #[tokio::test]
    async fn a_client_only_install_is_visible_in_the_managed_snapshot_without_a_reopen() {
        // The GUI panel that lists an instance's mods reads exactly this view
        // right after every browser install; if this needed a reopen to see
        // the recorded mod, the panel would stay stale until the workspace
        // was reloaded.
        let world = world().await;
        let outcome = apply(&world, &install("ROOTPROJ"), &[]).await;
        assert!(matches!(outcome.client, ClientModOutcome::Installed(_)));

        let snapshot = world
            .app
            .managed_mod_snapshot(world.client)
            .expect("snapshot");
        assert!(
            snapshot
                .mods
                .iter()
                .any(|entry| entry.identity.project_id() == Some("ROOTPROJ")),
            "the mod an install just recorded is in the same snapshot the GUI panel reads"
        );
    }

    /// A server crashing on a client-only mod is the reason the panel exists,
    /// and it can only offer that mod if it reads the server's own list.
    #[tokio::test]
    async fn a_servers_mods_are_read_from_its_own_recipe_and_can_be_turned_off() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;
        let host = crate::InstalledHost::Server(server);

        let snapshot = world.app.server_mod_snapshot(server).expect("server mods");
        let entry = snapshot
            .mods
            .iter()
            .find(|entry| entry.identity.project_id() == Some("ROOTPROJ"))
            .expect("the server has the mod that was synced to it");
        assert_eq!(entry.presence, crate::ModPresence::Installed);
        let path = entry.logical_path.clone();

        world
            .app
            .set_mod_enabled(host, &path, false)
            .expect("the mod is disabled");

        // `server_jars` lists the directory as it is, so this states both
        // halves: the name the loader scans for is gone, and the file is still
        // there under the suffix that hides it.
        let file_name = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .expect("the mod has a file name")
            .to_owned();
        let jars = world.server_jars(server);
        assert!(
            !jars.contains(&file_name),
            "a disabled mod must not be a jar the loader scans: {jars:?}"
        );
        assert!(
            jars.contains(&format!("{file_name}{}", crate::DISABLED_SUFFIX)),
            "the jar is kept, not deleted: {jars:?}"
        );
        assert_eq!(
            world
                .app
                .server_mod_snapshot(server)
                .expect("server mods")
                .mods
                .iter()
                .find(|entry| entry.identity.project_id() == Some("ROOTPROJ"))
                .expect("still recorded")
                .presence,
            crate::ModPresence::Disabled,
        );

        // The client it is linked to is a separate host and is untouched: the
        // whole point is to remove a mod from the server without changing the
        // reproduction the client represents.
        assert!(
            world
                .app
                .managed_mod_snapshot(world.client)
                .expect("client mods")
                .mods
                .iter()
                .any(|entry| entry.identity.project_id() == Some("ROOTPROJ")
                    && entry.presence == crate::ModPresence::Installed),
            "disabling a mod on a server must not disable it on the client"
        );
    }

    /// The whole point of reading a crash report: turning "startup failed"
    /// into a row in this server's own mods list that can be switched off.
    #[tokio::test]
    async fn a_crash_report_names_which_of_a_servers_mods_to_try_without() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;
        let host = crate::InstalledHost::Server(server);

        let installed = world
            .app
            .server_mod_snapshot(server)
            .expect("server mods")
            .mods
            .iter()
            .find(|entry| entry.identity.project_id() == Some("ROOTPROJ"))
            .cloned()
            .expect("the mod was synced to the server");

        let game_dir = ephervex_storage::metadata::server_game_dir(&world.server_root(server));
        let reports = game_dir.join("crash-reports");
        std::fs::create_dir_all(&reports).expect("crash reports directory");
        std::fs::write(
            reports.join("crash-2026-08-30_18.09.07-server.txt"),
            format!(
                "---- Minecraft Crash Report ----\n\n\
Description: Mod loading error has occurred\n\n\
-- Mod loading issue for: rootmod --\n\
Details:\n\
\tException message: java.lang.NoClassDefFoundError: net/minecraft/client/multiplayer/ClientLevel\n\
Stacktrace:\n\
\tat TRANSFORMER/rootmod@1.0/com.example.rootmod.RootMod.setup(RootMod.java:12) ~[{jar}:1.0]\n\n\
-- System Details --\n\
Details:\n\
\tMod List: \n\
\t\t{jar} |Root Mod |rootmod |1.0 |ERROR |Manifest: NOSIGNATURE\n",
                jar = installed.file_name
            ),
        )
        .expect("write crash report");

        let review = world
            .app
            .crash_review(host)
            .expect("the review is read")
            .expect("the server has a crash report");

        assert!(review.analysis.client_code_on_server);
        let suspect = review.mods.first().expect("a suspect was found");
        assert_eq!(suspect.suspect.mod_id, "rootmod");
        assert_eq!(
            suspect.logical_path.as_ref(),
            Some(&installed.logical_path),
            "the report's jar name resolves to a row the mods list can toggle"
        );
        assert_eq!(suspect.presence, Some(crate::ModPresence::Installed));
        assert_eq!(
            review.suggested().count(),
            1,
            "an installed mod the report named is worth suggesting"
        );

        // Once it is off, the same report must stop suggesting it: a
        // suggestion the user has already acted on is noise.
        world
            .app
            .set_mod_enabled(host, &installed.logical_path, false)
            .expect("the mod is disabled");
        let review = world
            .app
            .crash_review(host)
            .expect("the review is read")
            .expect("the crash report is still there");
        assert_eq!(
            review.mods.first().map(|entry| entry.presence),
            Some(Some(crate::ModPresence::Disabled)),
            "the suspect is still named, so the user can see what was done"
        );
        assert_eq!(review.suggested().count(), 0);
    }

    #[tokio::test]
    async fn a_dependency_another_synced_root_still_needs_is_kept() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;
        apply(&world, &install("SECONDPROJ"), &[server]).await;

        let shared = plan(&world, &remove(ROOT_V2)).await;
        assert_eq!(
            target(&shared, server).collected_dependencies().count(),
            0,
            "the library still has an owner on this server"
        );

        apply(&world, &remove(ROOT_V2), &[server]).await;

        assert_eq!(
            world.server_jars(server),
            vec![
                "libproj-LIBV1.jar".to_owned(),
                "secondproj-SECONDV1.jar".to_owned()
            ]
        );
    }

    /// Rewrites how the server's recipe owns the root mod, as a pack-owned mod
    /// moved to a newer release leaves it: the pack's own origin, with the
    /// release the pack declared remembered, beside the dependency its new
    /// release brought in.
    fn make_root_pack_owned(world: &World, server: ServerId, origin: ModOrigin) {
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(
            &world.server_root(server),
        ));
        let mut recipe = store.read_recipe().expect("recipe");
        let root = recipe
            .files
            .iter_mut()
            .find(|file| {
                file.identity
                    .as_ref()
                    .is_some_and(|identity| identity.project_id.as_deref() == Some("ROOTPROJ"))
            })
            .expect("the root mod is recorded");
        root.origin = origin;
        if origin == ModOrigin::PackDeclared {
            root.original_identity = Some(ephervex_pack::ProviderFileIdentity {
                provider: Some(ModProvider::Modrinth),
                project_id: Some("ROOTPROJ".to_owned()),
                version_id: Some("ROOTV1".to_owned()),
                file_id: None,
            });
        }
        store.write_recipe(&recipe).expect("write recipe");
    }

    #[tokio::test]
    async fn a_dependency_a_moved_pack_mod_needs_is_kept_when_another_mod_is_removed() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;
        apply(&world, &install("SECONDPROJ"), &[server]).await;
        make_root_pack_owned(&world, server, ModOrigin::PackDeclared);

        let plan = plan(&world, &remove("mods/secondproj-SECONDV1.jar")).await;

        assert_eq!(
            target(&plan, server).collected_dependencies().count(),
            0,
            "the pack mod's new release still needs the library"
        );
        apply(&world, &remove("mods/secondproj-SECONDV1.jar"), &[server]).await;
        assert_eq!(
            world.server_jars(server),
            vec![
                "libproj-LIBV1.jar".to_owned(),
                "rootproj-ROOTV2.jar".to_owned()
            ]
        );
    }

    #[tokio::test]
    async fn a_dependency_an_identified_override_jar_needs_is_kept_when_another_mod_is_removed() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;
        apply(&world, &install("SECONDPROJ"), &[server]).await;
        make_root_pack_owned(&world, server, ModOrigin::PackOverride);

        let plan = plan(&world, &remove("mods/secondproj-SECONDV1.jar")).await;

        assert_eq!(
            target(&plan, server).collected_dependencies().count(),
            0,
            "the override jar still needs the library"
        );
    }

    #[tokio::test]
    async fn a_server_already_at_the_release_is_repaired_only_when_its_jar_is_gone() {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;

        let current = plan(&world, &install("ROOTPROJ")).await;
        let current = target(&current, server);
        assert_eq!(current.state, LinkedTargetState::AlreadyCurrent);
        assert!(
            !current.selected_by_default,
            "there is nothing to do, so there is nothing to preselect"
        );

        let jar = ephervex_storage::metadata::server_game_dir(&world.server_root(server))
            .join("mods/rootproj-ROOTV2.jar");
        std::fs::remove_file(&jar).expect("delete the jar, as bisecting a crash does");

        let repair = plan(&world, &install("ROOTPROJ")).await;
        assert_eq!(target(&repair, server).state, LinkedTargetState::WillRepair);

        let outcome = apply(&world, &install("ROOTPROJ"), &[server]).await;

        assert!(result_for(&outcome, server).succeeded());
        assert!(jar.is_file(), "the recorded release is put back");
        assert_eq!(
            world
                .server_recipe(server)
                .managed_project(ModProvider::Modrinth, "ROOTPROJ")
                .and_then(|entry| entry.identity.as_ref())
                .and_then(|identity| identity.version_id.as_deref()),
            Some("ROOTV2"),
            "a repair changes nothing about what the server records"
        );
    }

    #[tokio::test]
    async fn installing_a_release_the_server_recipe_lists_but_does_not_take_records_the_server_side()
     {
        let world = world().await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        apply(&world, &install("ROOTPROJ"), &[server]).await;

        // The state reconstruction leaves behind: the release is listed and
        // the entry says the server does not take it.
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(
            &world.server_root(server),
        ));
        let mut recipe = store.read_recipe().expect("recipe");
        for file in &mut recipe.files {
            if file.logical_path == Path::new("mods/rootproj-ROOTV2.jar") {
                file.server = SideRequirement::Unsupported;
                file.selected = None;
            }
        }
        store.write_recipe(&recipe).expect("write recipe");
        let jar = ephervex_storage::metadata::server_game_dir(&world.server_root(server))
            .join("mods/rootproj-ROOTV2.jar");
        std::fs::remove_file(&jar).expect("delete the jar");

        let outcome = apply(&world, &install("ROOTPROJ"), &[server]).await;

        assert!(result_for(&outcome, server).succeeded());
        assert!(jar.is_file());
        let recorded = world.server_recipe(server);
        let entry = recorded
            .managed_project(ModProvider::Modrinth, "ROOTPROJ")
            .expect("entry");
        assert!(
            entry.is_installed_on(PackSide::Server, &OptionalSelection::none()),
            "a jar on the server has to be a mod the server's record takes"
        );
    }

    // -- the policy, without a catalog -------------------------------------

    #[test]
    fn only_a_server_that_already_manages_the_root_or_declares_it_required_starts_selected() {
        let change = LinkedTargetState::WillChangeVersion {
            from: "A".to_owned(),
            to: "B".to_owned(),
        };
        for state in [
            &change,
            &LinkedTargetState::WillRepair,
            &LinkedTargetState::WillRemove,
        ] {
            for side in [
                SideRequirement::Required,
                SideRequirement::Optional,
                SideRequirement::Unknown,
            ] {
                assert!(
                    default_selection(state, side),
                    "a server already managing the root stays in step: {state:?} {side:?}"
                );
            }
        }

        assert!(default_selection(
            &LinkedTargetState::WillInstall,
            SideRequirement::Required
        ));
        for side in [SideRequirement::Optional, SideRequirement::Unknown] {
            assert!(
                !default_selection(&LinkedTargetState::WillInstall, side),
                "{side:?} is not a reason to write to a server nobody asked about"
            );
        }
        for state in [
            LinkedTargetState::AlreadyCurrent,
            LinkedTargetState::NotPresent,
        ] {
            assert!(!default_selection(&state, SideRequirement::Required));
        }
    }

    #[tokio::test]
    async fn a_dependency_a_linked_server_records_only_for_its_client_is_not_blocked_as_needed_there()
     {
        let world = world().await;
        world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("NEEDSUNK"),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("installs on the client");
        let server = world.link_server("Linked Server", MINECRAFT);
        let library = world
            .server_recipe(server)
            .managed_project(ModProvider::Modrinth, "UNKPROJ")
            .cloned()
            .expect("copied from the client");
        assert_eq!(library.origin, ModOrigin::RequiredDependency);
        assert!(!library.is_installed_on(PackSide::Server, &OptionalSelection::none()));

        let plan = plan(&world, &pinned("UNKPROJ", "UNKV1")).await;

        assert_eq!(
            target(&plan, server).state,
            LinkedTargetState::WillInstall,
            "nothing on the server needs a mod it does not have"
        );
    }

    #[test]
    fn every_target_state_names_a_distinct_reason_and_a_distinct_message() {
        let blocks = [
            LinkedTargetBlock::ServerUnsupported,
            LinkedTargetBlock::IncompatibleMinecraft {
                supported: Vec::new(),
            },
            LinkedTargetBlock::IncompatibleLoader {
                supported: Vec::new(),
            },
            LinkedTargetBlock::ExactReleaseUnavailable,
            LinkedTargetBlock::ServerNotInstalled,
            LinkedTargetBlock::NoLongerLinked,
            LinkedTargetBlock::ProviderUnavailable,
            LinkedTargetBlock::StateUnavailable,
            LinkedTargetBlock::IsolationActive,
            LinkedTargetBlock::PackOwned,
            LinkedTargetBlock::ServerDependency,
            LinkedTargetBlock::MovesAnotherMod,
        ];
        let ids: BTreeSet<&str> = blocks.iter().map(LinkedTargetBlock::message_id).collect();
        assert_eq!(ids.len(), blocks.len(), "two refusals share a sentence");
        let names: BTreeSet<&str> = blocks.iter().map(LinkedTargetBlock::as_str).collect();
        assert_eq!(names.len(), blocks.len());
        assert!(
            blocks
                .iter()
                .all(|block| !LinkedTargetState::Blocked(block.clone()).is_actionable())
        );
    }

    // -- changing one client mod while its dependencies are installed -------

    const MOVE_V1: &str = "mods/moveproj-MOVEV1.jar";

    /// Installs the moving mod and its library at their older releases.
    async fn client_with_the_older_moving_mod_and_library(
        world: &World,
        library_origin: ModOrigin,
    ) {
        for (project, version) in [("MOVEPROJ", "MOVEV1"), ("NEWLIB", "NEWV1")] {
            world
                .app
                .install_mods(
                    world.client,
                    &ModInstallRequest::new(project)
                        .from_provider(ModProvider::Modrinth)
                        .at_version(version),
                    &silent(),
                    &CancellationToken::new(),
                )
                .await
                .expect("the older release installs");
        }
        let root = world.app.client(world.client).expect("client").root;
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(&root));
        let mut recipe = store.read_recipe().expect("recipe");
        recipe
            .files
            .iter_mut()
            .find(|file| {
                file.identity
                    .as_ref()
                    .is_some_and(|identity| identity.project_id.as_deref() == Some("NEWLIB"))
            })
            .expect("the library is recorded")
            .origin = library_origin;
        store.write_recipe(&recipe).expect("write recipe");
    }

    fn client_recorded(world: &World, project: &str) -> (String, ModOrigin) {
        let recipe = world
            .app
            .pack_recipe(world.client)
            .expect("recipe")
            .expect("one was written");
        let entry = recipe
            .managed_project(ModProvider::Modrinth, project)
            .expect("the project is recorded");
        (
            entry
                .identity
                .as_ref()
                .and_then(|identity| identity.version_id.clone())
                .expect("a release"),
            entry.origin,
        )
    }

    fn written_projects(files: &[crate::mutation::PlannedFile]) -> Vec<&str> {
        files
            .iter()
            .filter_map(|file| file.project_id.as_deref())
            .collect()
    }

    #[tokio::test]
    async fn changing_a_mod_keeps_a_pack_declared_dependency_at_its_declared_release() {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::PackDeclared).await;
        let choice = crate::mutation::ModVersionChoice::Exact("MOVEV2".to_owned());
        let target = Path::new(MOVE_V1);

        let preview = world
            .app
            .plan_mod_version_change(
                world.client,
                target,
                &choice,
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("a plan");
        assert_eq!(
            written_projects(&preview.installs),
            vec!["MOVEPROJ"],
            "the preview shows only what is written, and the library is not moved"
        );

        let mutation = world
            .app
            .change_managed_mod_version(
                world.client,
                target,
                &choice,
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the change applies");

        assert_eq!(written_projects(&mutation.plan.installs), vec!["MOVEPROJ"]);
        assert_eq!(
            client_recorded(&world, "NEWLIB"),
            ("NEWV1".to_owned(), ModOrigin::PackDeclared),
            "the pack's library keeps its release and its ownership"
        );
        assert_eq!(client_recorded(&world, "MOVEPROJ").0, "MOVEV2");
        assert_eq!(
            world.client_jars(),
            vec![
                "moveproj-MOVEV2.jar".to_owned(),
                "newlib-NEWV1.jar".to_owned()
            ]
        );
    }

    /// Each pin a plan reports as not followed: the project, the release it
    /// names, the mods naming it, and the release used instead.
    fn unfollowed_pins(warnings: &[PlanWarning]) -> Vec<(&str, &str, Vec<&str>, &str)> {
        warnings
            .iter()
            .filter_map(|warning| match warning {
                PlanWarning::PinNotFollowed {
                    project_id,
                    pinned_version,
                    pinned_by,
                    used_version,
                } => Some((
                    project_id.as_str(),
                    pinned_version.as_str(),
                    pinned_by.iter().map(String::as_str).collect(),
                    used_version.as_str(),
                )),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_release_pinning_a_pack_declared_dependency_elsewhere_keeps_it_with_a_warning() {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::PackDeclared).await;
        let choice = crate::mutation::ModVersionChoice::Exact("MOVEV3".to_owned());

        let mutation = world
            .app
            .change_managed_mod_version(
                world.client,
                Path::new(MOVE_V1),
                &choice,
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("a pin does not refuse the change");

        assert_eq!(
            unfollowed_pins(&mutation.plan.warnings),
            vec![("NEWLIB", "NEWV2", vec!["MOVEPROJ"], "NEWV1")]
        );
        assert_eq!(
            world.client_jars(),
            vec![
                "moveproj-MOVEV3.jar".to_owned(),
                "newlib-NEWV1.jar".to_owned()
            ],
            "the pack's library stays where it is"
        );
        assert_eq!(client_recorded(&world, "NEWLIB").0, "NEWV1");
    }

    #[tokio::test]
    async fn a_release_pinning_an_automatic_dependency_elsewhere_moves_it() {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::RequiredDependency).await;
        let choice = crate::mutation::ModVersionChoice::Exact("MOVEV3".to_owned());

        let mutation = world
            .app
            .change_managed_mod_version(
                world.client,
                Path::new(MOVE_V1),
                &choice,
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("an automatic dependency follows what requires it");

        let mut written = written_projects(&mutation.plan.installs);
        written.sort_unstable();
        assert_eq!(written, vec!["MOVEPROJ", "NEWLIB"]);
        assert_eq!(
            mutation
                .plan
                .installs
                .iter()
                .find(|file| file.project_id.as_deref() == Some("NEWLIB"))
                .and_then(|file| file.replaces_version_id.as_deref()),
            Some("NEWV1"),
            "the plan says which release the library replaces"
        );
        assert_eq!(client_recorded(&world, "NEWLIB").0, "NEWV2");
        assert_eq!(
            world.client_jars(),
            vec![
                "moveproj-MOVEV3.jar".to_owned(),
                "newlib-NEWV2.jar".to_owned()
            ]
        );
    }

    #[tokio::test]
    async fn a_release_pinning_a_dependency_another_installed_mod_lists_moves_it_with_a_warning() {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::RequiredDependency).await;
        world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("PINNER")
                    .from_provider(ModProvider::Modrinth)
                    .at_version("PINNERV1"),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("a mod that needs the older library release installs");

        let mutation = world
            .app
            .change_managed_mod_version(
                world.client,
                Path::new(MOVE_V1),
                &crate::mutation::ModVersionChoice::Exact("MOVEV3".to_owned()),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the release another mod lists is a warning, not a refusal");

        assert_eq!(
            unfollowed_pins(&mutation.plan.warnings),
            vec![("NEWLIB", "NEWV1", vec!["PINNER"], "NEWV2")]
        );
        assert_eq!(client_recorded(&world, "NEWLIB").0, "NEWV2");
    }

    /// Rewrites how a server's recipe owns one project.
    fn set_server_origin(world: &World, server: ServerId, project: &str, origin: ModOrigin) {
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(
            &world.server_root(server),
        ));
        let mut recipe = store.read_recipe().expect("recipe");
        recipe
            .files
            .iter_mut()
            .find(|file| {
                file.identity
                    .as_ref()
                    .is_some_and(|identity| identity.project_id.as_deref() == Some(project))
            })
            .expect("the project is recorded")
            .origin = origin;
        store.write_recipe(&recipe).expect("write recipe");
    }

    #[tokio::test]
    async fn a_server_does_not_move_a_pack_declared_mod_because_a_synced_release_pins_another() {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::RequiredDependency).await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        set_server_origin(&world, server, "NEWLIB", ModOrigin::PackDeclared);

        let plan = plan(&world, &change(MOVE_V1, "MOVEV3")).await;

        let target = target(&plan, server);
        assert_eq!(
            target.state.block(),
            None,
            "a pin does not block the sync on its own"
        );
        assert_eq!(
            written_projects(&target.installs),
            vec!["MOVEPROJ"],
            "the server's pack mod stays where its pack put it"
        );
        assert_eq!(
            unfollowed_pins(&target.warnings),
            vec![("NEWLIB", "NEWV2", vec!["MOVEPROJ"], "NEWV1")]
        );
    }

    const NEWLIB_V1: &str = "mods/newlib-NEWV1.jar";

    #[tokio::test]
    async fn a_dependency_a_mod_pulled_in_moves_to_the_chosen_release_and_stays_a_dependency() {
        let world = world().await;
        world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("MOVEPROJ")
                    .from_provider(ModProvider::Modrinth)
                    .at_version("MOVEV2"),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the mod installs with its library");
        assert_eq!(
            client_recorded(&world, "NEWLIB"),
            ("NEWV2".to_owned(), ModOrigin::RequiredDependency)
        );

        world
            .app
            .change_managed_mod_version(
                world.client,
                Path::new("mods/newlib-NEWV2.jar"),
                &crate::mutation::ModVersionChoice::Exact("NEWV1".to_owned()),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the library moves to the release a report names");

        assert_eq!(
            client_recorded(&world, "NEWLIB"),
            ("NEWV1".to_owned(), ModOrigin::RequiredDependency),
            "the library is still collected with the mod that needs it"
        );
        assert_eq!(client_recorded(&world, "MOVEPROJ").0, "MOVEV2");
        assert_eq!(
            world.client_jars(),
            vec![
                "moveproj-MOVEV2.jar".to_owned(),
                "newlib-NEWV1.jar".to_owned()
            ]
        );
    }

    #[tokio::test]
    async fn installing_another_mod_keeps_the_release_a_dependency_was_moved_to() {
        let world = world().await;
        world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("MOVEPROJ")
                    .from_provider(ModProvider::Modrinth)
                    .at_version("MOVEV2"),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the mod installs with its library");
        world
            .app
            .change_managed_mod_version(
                world.client,
                Path::new("mods/newlib-NEWV2.jar"),
                &crate::mutation::ModVersionChoice::Exact("NEWV1".to_owned()),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the library moves back");

        let installed = world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("SHARER").from_provider(ModProvider::Modrinth),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("a second mod needing the library installs beside the chosen release");

        assert_eq!(
            installed
                .plan
                .already_installed
                .iter()
                .map(|project| (project.project_id.as_str(), project.version_id.as_str()))
                .collect::<Vec<_>>(),
            vec![("NEWLIB", "NEWV1")]
        );
        assert_eq!(
            client_recorded(&world, "NEWLIB"),
            ("NEWV1".to_owned(), ModOrigin::RequiredDependency)
        );
        assert_eq!(
            world.client_jars(),
            vec![
                "moveproj-MOVEV2.jar".to_owned(),
                "newlib-NEWV1.jar".to_owned(),
                "sharer-SHAREV1.jar".to_owned()
            ]
        );
    }

    #[tokio::test]
    async fn a_dependency_another_mod_lists_at_its_release_changes_with_a_warning() {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::RequiredDependency).await;
        world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("PINNER")
                    .from_provider(ModProvider::Modrinth)
                    .at_version("PINNERV1"),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("a mod that needs the older library release installs");

        let planned = world
            .app
            .plan_mod_version_change(
                world.client,
                Path::new(NEWLIB_V1),
                &crate::mutation::ModVersionChoice::Exact("NEWV2".to_owned()),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("a plan");
        assert_eq!(
            unfollowed_pins(&planned.warnings),
            vec![("NEWLIB", "NEWV1", vec!["PINNER"], "NEWV2")],
            "the plan names the mod that lists the old release"
        );

        let mutation = world
            .app
            .change_managed_mod_version(
                world.client,
                Path::new(NEWLIB_V1),
                &crate::mutation::ModVersionChoice::Exact("NEWV2".to_owned()),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the release another mod lists is a warning, not a refusal");

        assert_eq!(
            unfollowed_pins(&mutation.plan.warnings),
            vec![("NEWLIB", "NEWV1", vec!["PINNER"], "NEWV2")]
        );
        assert_eq!(client_recorded(&world, "NEWLIB").0, "NEWV2");
        assert_eq!(client_recorded(&world, "PINNER").0, "PINNERV1");
    }

    #[tokio::test]
    async fn a_linked_install_keeps_the_library_on_the_server_as_on_the_client() {
        let world = world().await;
        world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("NEWLIB")
                    .from_provider(ModProvider::Modrinth)
                    .at_version("NEWV2"),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the library installs");
        let root = world.app.client(world.client).expect("client").root;
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(&root));
        let mut recipe = store.read_recipe().expect("recipe");
        for file in &mut recipe.files {
            file.origin = ModOrigin::RequiredDependency;
        }
        store.write_recipe(&recipe).expect("write recipe");
        let server = world.link_server("Reproduction Server", MINECRAFT);
        set_server_origin(&world, server, "NEWLIB", ModOrigin::RequiredDependency);

        let plan = plan(&world, &pinned("PINNER", "PINNERV1")).await;

        let expected = vec![("NEWLIB", "NEWV1", vec!["PINNER"], "NEWV2")];
        let ClientModPlan::Install(client) = &plan.client_plan else {
            panic!("an install plan");
        };
        assert_eq!(unfollowed_pins(&client.warnings), expected);
        let target = target(&plan, server);
        assert_eq!(target.state, LinkedTargetState::WillInstall);
        assert_eq!(
            written_projects(&target.installs),
            vec!["PINNER"],
            "the server keeps its automatic library where the client keeps it"
        );
        assert_eq!(unfollowed_pins(&target.warnings), expected);
    }

    #[tokio::test]
    async fn installing_a_mod_that_lists_another_release_of_an_installed_library_keeps_it() {
        let world = world().await;
        world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("NEWLIB")
                    .from_provider(ModProvider::Modrinth)
                    .at_version("NEWV2"),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("the library installs");

        let installed = world
            .app
            .install_mods(
                world.client,
                &ModInstallRequest::new("PINNER")
                    .from_provider(ModProvider::Modrinth)
                    .at_version("PINNERV1"),
                &silent(),
                &CancellationToken::new(),
            )
            .await
            .expect("a mod listing another release of the library installs beside it");

        assert_eq!(
            unfollowed_pins(&installed.plan.warnings),
            vec![("NEWLIB", "NEWV1", vec!["PINNER"], "NEWV2")]
        );
        assert_eq!(
            client_recorded(&world, "NEWLIB"),
            ("NEWV2".to_owned(), ModOrigin::UserSelected)
        );
        assert_eq!(
            world.client_jars(),
            vec![
                "newlib-NEWV2.jar".to_owned(),
                "pinner-PINNERV1.jar".to_owned()
            ]
        );
    }

    #[tokio::test]
    async fn a_linked_server_moves_a_dependency_with_its_client() {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::RequiredDependency).await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        set_server_origin(&world, server, "NEWLIB", ModOrigin::RequiredDependency);

        let plan = plan(&world, &change(NEWLIB_V1, "NEWV2")).await;

        let target = target(&plan, server);
        assert_eq!(target.state.block(), None);
        assert_eq!(written_projects(&target.installs), vec!["NEWLIB"]);
    }

    #[tokio::test]
    async fn a_linked_server_changes_a_mod_one_of_its_mods_lists_at_its_release_with_a_warning() {
        for origin in [ModOrigin::RequiredDependency, ModOrigin::UserSelected] {
            a_linked_server_changes_a_pinned_release(origin).await;
        }
    }

    async fn a_linked_server_changes_a_pinned_release(origin: ModOrigin) {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::RequiredDependency).await;
        let server = world.link_server("Reproduction Server", MINECRAFT);
        set_server_origin(&world, server, "NEWLIB", origin);
        let store = SourceStore::new(ephervex_storage::metadata::source_dir(
            &world.server_root(server),
        ));
        let mut recipe = store.read_recipe().expect("recipe");
        recipe
            .files
            .iter_mut()
            .find(|file| {
                file.identity
                    .as_ref()
                    .is_some_and(|identity| identity.project_id.as_deref() == Some("MOVEPROJ"))
            })
            .expect("the server records the mod")
            .relations = Some(vec![ephervex_pack::RecipeRelation {
            kind: ephervex_model::ModRelationKind::Required,
            target: ephervex_pack::RelationTarget::Project {
                project_id: "NEWLIB".to_owned(),
                version_id: Some("NEWV1".to_owned()),
            },
        }]);
        store.write_recipe(&recipe).expect("write recipe");

        let plan = plan(&world, &change(NEWLIB_V1, "NEWV2")).await;

        let target = target(&plan, server);
        assert_eq!(target.state.block(), None, "{origin:?}");
        assert_eq!(
            target.state,
            LinkedTargetState::WillChangeVersion {
                from: "NEWV1".to_owned(),
                to: "NEWV2".to_owned()
            },
            "{origin:?}"
        );
        assert_eq!(
            unfollowed_pins(&target.warnings),
            vec![("NEWLIB", "NEWV1", vec!["MOVEPROJ"], "NEWV2")],
            "{origin:?}"
        );
    }

    #[tokio::test]
    async fn a_server_target_lists_only_what_it_would_write() {
        let world = world().await;
        client_with_the_older_moving_mod_and_library(&world, ModOrigin::RequiredDependency).await;
        let server = world.link_server("Reproduction Server", MINECRAFT);

        let plan = plan(&world, &change(MOVE_V1, "MOVEV2")).await;

        assert_eq!(
            written_projects(&target(&plan, server).installs),
            vec!["MOVEPROJ"],
            "a library the server already holds at the right release is not an install"
        );
    }
}
