//! Dedicated-server application services composed through `ephervex-server`.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};

use chrono::Utc;
use ephervex_download::scratch::{ScratchOwner, sweep_abandoned};
use ephervex_download::{CacheLayout, OperationReporter, ProgressSink};
use ephervex_model::{
    AccountKind, AttentionReason, ImportSourceKind, InstanceId, JavaOverride, JvmSettings,
    OperationId, ServerId, ServerInstallation, ServerLaunch, ServerRelativePath,
};
use ephervex_pack::{
    ArtifactFetch, PackError, PackRecipe, ServerMaterializeRequest, SourceStore, UnknownServerFiles,
};
use ephervex_server::{
    CaptureHealth, CaptureRetention, CapturedLine, ControlAction, ControlResponse,
    EulaConsentRecord, EulaStatus, NetworkProperties, OperatorListing, OperatorsDocument,
    PendingProperties, PropertiesDocument, PropertiesLock, RuntimeClassification,
    SERVER_PROPERTIES_FILE, ServerBind, ServerCommand, ServerObserver, ServerStatistics,
    ServerSupervisor, ServerWarning, accepted_record, classify_runtime, clear_stale_runtime,
    materialize_eula_file, read_properties_file, revoked_record, save_while_running, send_control,
};
use ephervex_storage::{
    FileDisposition, MetadataError, NetworkAccess, NewServer, RegistryError, ServerCommit,
    ServerCommitWarning, ServerNetworkSettings, ServerOperatorIdentity, ServerOperatorProfile,
    ServerOperatorSetup, ServerPortSelection, ServerRecord,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::app::{App, JavaPlanRequest, JavaTarget};
use crate::instance::validated_entity_name;
use crate::live_diagnostics::{LogScanner, UnsavedOutput};
use crate::runner::Hosting;
use crate::server_pack::{
    ServerArchiveEvidence, ServerArchiveInstall, ServerContentSource, archive_import_source,
    launch_reserved,
};
use crate::{CoreError, CoreResult};

const EULA_FILE: &str = "eula.txt";
const OPERATORS_FILE: &str = "ops.json";
/// The most of `ops.json` read for display.
const OPERATORS_FILE_LIMIT_BYTES: u64 = 1024 * 1024;
/// How many captured lines of the latest run are read for statistics.
const STATISTICS_CAPTURE_LINES: usize = 2_000;
const DEFAULT_SERVER_PORT: u16 = 25_565;
const AUTOMATIC_PORT_CANDIDATES: usize = 100;

#[derive(Debug, Clone, Default)]
pub struct ServerCreateOptions {
    pub java_path: Option<PathBuf>,
    pub install_java_if_missing: bool,
    /// What to do with recipe entries whose server applicability the pack
    /// never declared. Reconstructing them is the default; see
    /// [`UnknownServerFiles`].
    ///
    /// Meaningless when [`Self::content`] names an archive: there is no
    /// reconstruction to make a decision about.
    pub unknown_server_files: UnknownServerFiles,
    /// Where the server's content comes from.
    ///
    /// Reconstruction from the linked client's recipe by default. An archive
    /// published as a pack's server files replaces that entirely, for a linked
    /// and a standalone server alike.
    pub content: ServerContentSource,
    /// Where to report the loader install and the content reconstruction, for
    /// a caller that is showing this work to someone.
    ///
    /// An option rather than a parameter because most callers do not watch:
    /// creating a server from a command line, or from a test, has nobody to
    /// tell. Without one, both stages report into a silent reporter as they
    /// always have.
    pub reporter: Option<OperationReporter>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerPersistenceHealth {
    Healthy,
    IndexOutOfSync,
    MissingRoot,
    MetadataMissing,
    MetadataCorrupt,
    MetadataUnsupported,
    IdentityConflict,
}

impl ServerPersistenceHealth {
    #[must_use]
    pub const fn permits_launch_and_mutation(&self) -> bool {
        matches!(self, Self::Healthy | Self::IndexOutOfSync)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatus {
    pub record: ServerRecord,
    pub persistence: ServerPersistenceHealth,
    pub runtime: RuntimeClassification,
    /// Properties saved while the running process was already up, which it
    /// reads only once it is restarted. Empty while the server is stopped.
    pub properties_awaiting_restart: Vec<String>,
}

/// When saved server properties reach the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertiesTakeEffect {
    /// The server is stopped and reads them when it next starts.
    NextStart,
    /// The server is running and reads them only once it is restarted.
    Restart,
}

/// What a save of server properties stored, and when the game reads it.
#[derive(Debug, Clone)]
pub struct SavedServerProperties {
    pub record: ServerRecord,
    pub takes_effect: PropertiesTakeEffect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureSnapshot {
    pub lines: Vec<CapturedLine>,
    pub health: CaptureHealth,
    pub retention: CaptureRetention,
    /// A segment listed for this snapshot was removed by retention before it
    /// could be read, so its lines are missing from `lines`.
    pub pruned_while_reading: bool,
}

/// How many of a stopped server's last output lines are read for a runtime
/// failure: the JVM's error and the stack trace that follows it.
const SERVER_FAILURE_LINES: usize = 200;

/// A fully validated server start whose process ownership can move onto the
/// application's supervision task.
pub(super) struct PreparedServerStart {
    command: ServerCommand,
    root: PathBuf,
    capture: PathBuf,
    /// The id every launcher log line for this start carries, kept so the
    /// supervision that follows the preparation logs under the same one.
    operation: OperationId,
    /// The server's claim, kept from the moment it was found stopped until its
    /// supervisor owns the runtime lock.
    claim: Option<ephervex_storage::HostClaim>,
    /// Where this run's start and end are recorded in the server's history.
    history: Option<ServerHistory>,
}

/// Where one server run records what happened to it.
#[derive(Debug, Clone)]
pub(super) struct ServerHistory {
    paths: ephervex_storage::Paths,
    id: ServerId,
    /// The address the run is expected to listen on.
    address: String,
}

impl ServerHistory {
    fn record(&self, kind: ephervex_storage::HostEventKind, subject: &str) {
        if let Err(error) = ephervex_storage::append_host_event(
            &self.paths,
            ephervex_storage::EventHost::Server(self.id),
            &ephervex_storage::HostEvent::now(kind, subject, ""),
        ) {
            tracing::warn!(%error, "could not record a host event");
        }
    }
}

/// Passes every event of a supervised run on to `observer`, recording in
/// `history` that the server started once its process really did. Finished by
/// dropping the returned observer and waiting for the task.
fn recording_observer(
    observer: &ServerObserver,
    history: ServerHistory,
) -> (ServerObserver, tokio::task::JoinHandle<()>) {
    let (supervised, mut events) = ServerObserver::channel();
    let outer = observer.clone();
    let task = tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            if matches!(event, ephervex_server::ServerEvent::Started { .. }) {
                history.record(
                    ephervex_storage::HostEventKind::ServerStarted,
                    &history.address,
                );
            }
            outer.emit(event);
        }
    });
    (supervised, task)
}

/// A server running under a runner of its own, as [`App::start_server_detached`]
/// reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetachedServer {
    /// The server's Java process.
    pub pid: u32,
}

/// Forwards the downloads a server start makes into the server event stream, so
/// a frontend watches one stream for the whole start.
#[derive(Debug)]
struct ServerDownloadProgress {
    observer: ServerObserver,
}

impl ProgressSink for ServerDownloadProgress {
    fn operation_changed(&self, operation: &ephervex_model::Operation) {
        self.observer
            .emit(ephervex_server::ServerEvent::Downloading(Box::new(
                operation.clone(),
            )));
    }
}

/// The localized sentence telling a user what a server commit warning means.
#[must_use]
pub fn server_commit_warning_message(warning: &ServerCommitWarning) -> String {
    let (id, detail) = match warning {
        ServerCommitWarning::IndexOutOfSync { detail } => {
            ("server-change-index-out-of-sync", detail)
        }
        ServerCommitWarning::MetadataNotDurable { detail } => ("server-change-not-durable", detail),
    };
    ephervex_i18n::lookup_args(id, [("detail", ephervex_i18n::Arg::from(detail.as_str()))])
}

impl App {
    fn resolve_creation_network(&self, request: &mut NewServer) -> CoreResult<()> {
        match request.port_selection {
            ServerPortSelection::Explicit(port) => {
                request.network.port = port;
                if let Some(online) = request.online_mode {
                    request.network.online_mode = online;
                }
                let _ = network_properties(&request.network)?;
            }
            ServerPortSelection::PortOnly(port) => {
                let defaults = &self.config().server_defaults;
                request.network = ServerNetworkSettings {
                    online_mode: request.online_mode.unwrap_or(defaults.online_mode),
                    access: defaults.network_access,
                    bind_address: None,
                    port,
                };
                let _ = network_properties(&request.network)?;
            }
            ServerPortSelection::Automatic => {
                let defaults = &self.config().server_defaults;
                request.network = ServerNetworkSettings {
                    online_mode: request.online_mode.unwrap_or(defaults.online_mode),
                    access: defaults.network_access,
                    bind_address: None,
                    port: DEFAULT_SERVER_PORT,
                };
                let properties = network_properties(&request.network)?;
                let address = bind_address(&properties.bind);
                let assigned = self.registry().server_ports_in_use()?;
                request.network.port = select_available_port_with(
                    address,
                    DEFAULT_SERVER_PORT,
                    AUTOMATIC_PORT_CANDIDATES,
                    |port| assigned.contains(&port),
                    |socket| TcpListener::bind(socket).map(drop),
                )?;
            }
        }
        Ok(())
    }

    fn default_operator_setup(
        &self,
        network: &ServerNetworkSettings,
    ) -> Option<ServerOperatorSetup> {
        let defaults = &self.config().server_defaults;
        defaults
            .make_default_account_operator
            .then(|| ServerOperatorSetup {
                permission_level: defaults.operator_permission_level,
                profile: self.default_operator_profile(network),
            })
    }

    fn default_operator_profile(
        &self,
        network: &ServerNetworkSettings,
    ) -> Option<ServerOperatorProfile> {
        let (id, account) = self.config().active_account_config()?;
        let (id, identity) = if network.online_mode {
            if account.kind != AccountKind::Microsoft {
                return None;
            }
            (Uuid::parse_str(id).ok()?, ServerOperatorIdentity::Online)
        } else {
            (
                ephervex_auth::offline_uuid(&account.name),
                ServerOperatorIdentity::Offline,
            )
        };
        Some(ServerOperatorProfile {
            id,
            name: account.name.clone(),
            identity,
        })
    }

    /// Builds and installs a complete server in a hidden sibling before the
    /// final root is published.
    pub async fn create_server(
        &self,
        mut request: NewServer,
        options: &ServerCreateOptions,
        cancel: &CancellationToken,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        // Before the artifact cache is taken, and before any staging root exists.
        request.name = validated_entity_name(&request.name)?;
        let commit = self
            .with_artifact_cache(Box::pin(
                self.create_server_holding_the_cache(request, options, cancel),
            ))
            .await?;
        self.record_host_event(
            crate::mods::InstalledHost::Server(commit.record.id),
            ephervex_storage::HostEventKind::Created,
            crate::host_events::storage_event_subject(commit.record.storage),
            "",
        );
        Ok(commit)
    }

    async fn create_server_holding_the_cache(
        &self,
        mut request: NewServer,
        options: &ServerCreateOptions,
        cancel: &CancellationToken,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        self.resolve_creation_network(&mut request)?;
        let mut record = self.registry_for_services().prepare_server(request)?;
        record.operator_setup = self.default_operator_setup(&record.network);
        let linked_recipe = match options.content.archive() {
            // An archive is the server's whole content, so the client's recipe
            // is never read and nothing is reconstructed from it. The exact
            // Minecraft and loader selection still came from the client, by way
            // of `prepare_server`.
            Some(archive) => {
                validate_server_archive(archive, &record.minecraft_version, &record.loader)?;
                record.source = archive_import_source(archive);
                None
            }
            None => self.linked_server_recipe(&mut record, &options.unknown_server_files)?,
        };
        let client_source = self.linked_client_source(&record);
        let staging = staging_root(&record.root);
        if staging.exists() {
            return Err(storage_io(
                &staging,
                std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "server staging root already exists",
                ),
            ));
        }
        let cleanup = StagingCleanup::claim(staging.clone())
            .map_err(|source| storage_io(&staging, source))?;
        std::fs::create_dir_all(&staging).map_err(|source| storage_io(&staging, source))?;
        let target = ephervex_storage::metadata::server_game_dir(&staging);

        let java = self
            .plan_java_for_unindexed_server(
                &record.minecraft_version,
                &record.loader,
                &JavaPlanRequest {
                    target: JavaTarget::VersionOnly,
                    explicit_path: options.java_path.clone(),
                    install_if_missing: options.install_java_if_missing,
                    cancel: cancel.clone(),
                    reporter: options.reporter.clone(),
                },
            )
            .await?;
        if let Some(reporter) = options.reporter.as_ref() {
            reporter.set_stage(Some("operation-stage-installing-server".to_owned()));
        }
        let installed = self
            .install_server_version_reporting(
                &record.minecraft_version,
                &record.loader,
                &java.runtime.executable,
                &target,
                options.reporter.as_ref(),
                cancel,
            )
            .await?;
        record.installation = ServerInstallation::Installed {
            launch: normalize_launch(&target, &installed.launch)?,
        };
        let server_source = ephervex_storage::metadata::source_dir(&staging);
        if let Some(archive) = options.content.archive() {
            self.install_server_archive(ServerArchiveInstall {
                archive,
                name: &record.name,
                minecraft_version: &record.minecraft_version,
                loader: &record.loader,
                launch: record.installation.launch(),
                game_dir: &target,
                server_source: &server_source,
                client_source: client_source.as_deref(),
                reporter: options.reporter.as_ref(),
                cancel,
            })
            .await?;
        } else if let Some((client_root, recipe)) = linked_recipe {
            let unconfirmed_unknown = self
                .materialize_linked_server_recipe(
                    &recipe,
                    &client_root,
                    &target,
                    &server_source,
                    record.installation.launch(),
                    options,
                    cancel,
                )
                .await?;
            add_unknown_attention(&mut record, unconfirmed_unknown);
        }
        fill_property_defaults(
            &target.join(SERVER_PROPERTIES_FILE),
            self.server_property_defaults(),
        )?;
        merge_network_file(&target.join(SERVER_PROPERTIES_FILE), &record.network)?;
        materialize_operator_setup(&target, &record.network, record.operator_setup.as_ref())?;
        let committed = self
            .registry_for_services()
            .publish_staged_server(&record, &staging)?;
        cleanup.disarm();
        self.sync_linked_server_list(&committed.record, None);
        Ok(committed)
    }

    /// Installs a previously scaffolded record.
    pub async fn install_server(
        &self,
        id: ServerId,
        options: &ServerCreateOptions,
        cancel: &CancellationToken,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        self.with_artifact_cache(Box::pin(
            self.install_server_holding_the_cache(id, options, cancel),
        ))
        .await
    }

    async fn install_server_holding_the_cache(
        &self,
        id: ServerId,
        options: &ServerCreateOptions,
        cancel: &CancellationToken,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        let (claim, mut record) = self.claim_stopped_server(id)?;
        if record.installation.is_installed() {
            return Ok(ServerCommit::clean(record));
        }
        let target = ephervex_storage::metadata::server_game_dir(&record.root);
        ensure_empty_directory(&target)?;
        let linked_recipe = match options.content.archive() {
            Some(archive) => {
                validate_server_archive(archive, &record.minecraft_version, &record.loader)?;
                record.source = archive_import_source(archive);
                None
            }
            None => self.linked_server_recipe(&mut record, &options.unknown_server_files)?,
        };
        let client_source = self.linked_client_source(&record);
        let server_source = ephervex_storage::metadata::source_dir(&record.root);
        let owns_source = linked_recipe.is_some() || options.content.archive().is_some();
        if owns_source {
            ensure_empty_directory(&server_source)?;
        }
        let cleanup =
            InstallationCleanup::new(target.clone(), owns_source.then(|| server_source.clone()));
        let java = self
            .plan_java(
                Some(&record.minecraft_version),
                &JavaPlanRequest {
                    target: JavaTarget::Server(id),
                    explicit_path: options.java_path.clone(),
                    install_if_missing: options.install_java_if_missing,
                    cancel: cancel.clone(),
                    reporter: options.reporter.clone(),
                },
            )
            .await?;
        let installed = self
            .install_server_version(
                &record.minecraft_version,
                &record.loader,
                &java.runtime.executable,
                &target,
                cancel,
            )
            .await?;
        record.installation = ServerInstallation::Installed {
            launch: normalize_launch(&target, &installed.launch)?,
        };
        if let Some(archive) = options.content.archive() {
            self.install_server_archive(ServerArchiveInstall {
                archive,
                name: &record.name,
                minecraft_version: &record.minecraft_version,
                loader: &record.loader,
                launch: record.installation.launch(),
                game_dir: &target,
                server_source: &server_source,
                client_source: client_source.as_deref(),
                reporter: options.reporter.as_ref(),
                cancel,
            })
            .await?;
        } else if let Some((client_root, recipe)) = linked_recipe {
            let unconfirmed_unknown = self
                .materialize_linked_server_recipe(
                    &recipe,
                    &client_root,
                    &target,
                    &server_source,
                    record.installation.launch(),
                    options,
                    cancel,
                )
                .await?;
            add_unknown_attention(&mut record, unconfirmed_unknown);
        }
        fill_property_defaults(
            &target.join(SERVER_PROPERTIES_FILE),
            self.server_property_defaults(),
        )?;
        merge_network_file(&target.join(SERVER_PROPERTIES_FILE), &record.network)?;
        let committed = self
            .registry_for_services()
            .update_server_committed_claimed(&mut record, &claim)?;
        cleanup.disarm();
        Ok(committed)
    }

    /// Where a linked server's client keeps its retained source.
    ///
    /// `None` for a standalone server, and for a client that has gone missing:
    /// both mean there is no local record to recognize an archive's jars
    /// against, which costs identification and nothing else.
    fn linked_client_source(&self, record: &ServerRecord) -> Option<PathBuf> {
        let client = self.client(record.linked_client_id?).ok()?;
        Some(ephervex_storage::metadata::source_dir(&client.root))
    }

    /// The client's retained recipe, and the client instance's own root.
    ///
    /// The root rather than the retained source directory, because
    /// reconstruction reads both that and the client's game directory: a jar
    /// the user placed in the client themselves is recorded with no address to
    /// fetch it from, so the server takes its copy from the client.
    fn linked_server_recipe(
        &self,
        record: &mut ServerRecord,
        unknown_server_files: &UnknownServerFiles,
    ) -> CoreResult<Option<(PathBuf, PackRecipe)>> {
        let Some(client_id) = record.linked_client_id else {
            return Ok(None);
        };
        let client = self.current_client(client_id)?;
        let source = ephervex_storage::metadata::source_dir(&client.root);
        let store = SourceStore::new(&source);
        let recipe = if store.has_recipe() {
            store.read_recipe()?
        } else if client.source.kind == ImportSourceKind::Manual {
            PackRecipe::for_manual_instance(
                client.name.clone(),
                client.minecraft_version.clone(),
                client.loader.clone(),
            )
        } else {
            return Err(PackError::RecipeMissing {
                path: store.recipe_path(),
            }
            .into());
        };
        if recipe.minecraft_version != client.minecraft_version || recipe.loader != client.loader {
            return Err(PackError::RecipeTargetMismatch {
                client_minecraft: client.minecraft_version,
                recipe_minecraft: recipe.minecraft_version,
                client_loader: client.loader.to_string(),
                recipe_loader: recipe.loader.to_string(),
            }
            .into());
        }
        record.source = client.source;

        // Validate confirmations and retention before Java probing or loader
        // installation can do expensive work.
        let plan = recipe.server_reconstruction_plan(unknown_server_files)?;
        if let Some(layer) = plan.layers.iter().find(|layer| !layer.is_retained()) {
            return Err(PackError::RetainedLayerUnavailable {
                scope: layer.scope.as_str(),
                path: source,
            }
            .into());
        }
        Ok(Some((client.root.clone(), recipe)))
    }

    /// Lays a linked server's content down from the client's retained recipe.
    ///
    /// Crate-visible because it is the seam a server creation is built from:
    /// everything before it is Java and loader installation, and everything the
    /// recipe itself decides happens here.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn materialize_linked_server_recipe(
        &self,
        recipe: &PackRecipe,
        client_root: &Path,
        target: &Path,
        server_source: &Path,
        launch: Option<&ServerLaunch>,
        options: &ServerCreateOptions,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<PathBuf>> {
        let manager = self.artifact_manager()?;
        let reserved = launch_reserved(launch);
        let silent_reporter = OperationReporter::silent("server-content");
        let reporter = options.reporter.as_ref().unwrap_or(&silent_reporter);
        let materialized = ephervex_pack::materialize_server_recipe(ServerMaterializeRequest {
            recipe,
            unknown_server_files: &options.unknown_server_files,
            game_dir: target,
            client_game_dir: &ephervex_storage::metadata::client_game_dir(client_root),
            client_put_aside_dir: &ephervex_storage::metadata::put_aside_dir(client_root),
            client_source_dir: &ephervex_storage::metadata::source_dir(client_root),
            server_source_dir: server_source,
            reserved: &reserved,
            fetch: ArtifactFetch {
                manager: &manager,
                cache: &CacheLayout::new(self.paths().cache_dir()),
                // Reconstruction installs from the addresses and digests the
                // recipe already records, and never asks a provider what this
                // instance contains. Whether the *bytes* still need fetching is
                // a separate question: an artifact whose verified copy is in the
                // shared cache is copied straight out of it, and one that has
                // been collected out of it has to come back from its source,
                // which for some providers means authenticating. So a credential
                // is available here and is asked for per file, only when a fetch
                // is unavoidable.
                credentials: &self.provider_credentials(),
                reporter,
                cancel,
            },
        })
        .await;
        let materialized = match materialized {
            Ok(materialized) => materialized,
            Err(source) => {
                let missing = match &source {
                    PackError::FileDownloadsMissing { path } => recipe
                        .files
                        .iter()
                        .find(|file| file.display_name() == *path)
                        .map(|file| file.logical_path.clone()),
                    _ => None,
                };
                let error = CoreError::from(source);
                let Some(logical_path) = missing else {
                    return Err(error);
                };
                return Err(self
                    .as_recorded_manual_acquisition(error, recipe, &logical_path, reporter, cancel)
                    .await);
            }
        };
        // A cancel that lands after the last pack step must still stop the
        // server from being published.
        if cancel.is_cancelled() {
            return Err(PackError::Canceled.into());
        }
        Ok(materialized.unconfirmed_unknown)
    }

    pub fn server_status(&self, id: ServerId) -> CoreResult<ServerStatus> {
        let indexed = self.server(id)?;
        let persistence = persistence_health(self, &indexed);
        let runtime = match classify_runtime(&indexed.root) {
            Ok(runtime) => runtime,
            Err(_) => RuntimeClassification::UnknownRunning {
                supervisor: synthetic_unverifiable_evidence(),
                child: None,
            },
        };
        let properties_awaiting_restart = if runtime.is_controlled() {
            properties_awaiting_restart(&indexed.root)
        } else {
            Vec::new()
        };
        Ok(ServerStatus {
            record: indexed,
            persistence,
            runtime,
            properties_awaiting_restart,
        })
    }

    pub fn delete_server(&self, id: ServerId, files: FileDisposition) -> CoreResult<()> {
        // The recipe gate first, as a session start takes it, so a deletion and
        // a session naming this server cannot both pass their checks.
        let _gate = crate::host_recipe_gate::hold_blocking(
            self.registry(),
            crate::InstalledHost::Server(id),
        )?;
        let _claim = self
            .registry()
            .claim_host(ephervex_storage::RecordRef::Server(id))?;
        let record = self.server_for_deletion(id, files)?;
        refuse_if_running(&record)?;
        if let Some(leader) = self.isolation_leader(id)? {
            return Err(crate::IsolationError::OwnedByClient {
                server: record.name,
                client: leader.name,
            }
            .into());
        }
        self.delete_claimed_server(&record, files)
    }

    /// The deletion itself, for a caller that holds the server's claim and has
    /// found it stopped.
    pub(crate) fn delete_claimed_server(
        &self,
        record: &ServerRecord,
        files: FileDisposition,
    ) -> CoreResult<()> {
        self.forget_linked_server_list_entry(record);
        Ok(self
            .registry_for_services()
            .delete_server(record.id, files)?)
    }

    /// Stops every running linked server of a client that is about to be deleted.
    ///
    /// A server whose files are kept is stopped cleanly where it allows it, and
    /// killed otherwise. A server that cannot be stopped through its supervisor
    /// refuses before any server is stopped. A stop that fails refuses too, and
    /// the other servers stay stopped.
    pub(crate) async fn stop_linked_servers_for_deletion(
        &self,
        client: InstanceId,
        files: FileDisposition,
    ) -> CoreResult<()> {
        let mut running = Vec::new();
        for id in self.linked_server_ids(client)? {
            let record = self.server_for_deletion(id, files)?;
            let runtime = settled_runtime(&record.root)?;
            if stoppable_for_deletion(&runtime) {
                running.push(record);
            } else if runtime.may_be_running() {
                return Err(CoreError::LinkedServerUnstoppable { name: record.name });
            }
        }
        // Concurrent, and every stop runs to its end, so a failure leaves none half done.
        futures_util::future::join_all(
            running
                .iter()
                .map(|record| stop_then_kill(record, files == FileDisposition::Keep)),
        )
        .await
        .into_iter()
        .collect()
    }

    pub fn server_properties(&self, id: ServerId) -> CoreResult<PropertiesDocument> {
        let record = self.canonical_server_for_mutation(id)?;
        read_properties(&server_properties_path(&record))
    }

    /// The properties the server's next process reads: the file, with the
    /// values saved while it ran set again where it wrote over them.
    pub fn server_properties_at_next_start(&self, id: ServerId) -> CoreResult<PropertiesDocument> {
        let record = self.canonical_server_for_mutation(id)?;
        let mut document = read_properties(&server_properties_path(&record))?;
        PendingProperties::read(&record.root)?.apply_to(&mut document)?;
        Ok(document)
    }

    /// Sets one general property. A running server reads it once restarted;
    /// nothing here restarts it.
    pub fn set_server_property(
        &self,
        id: ServerId,
        key: &str,
        value: &str,
    ) -> CoreResult<PropertiesTakeEffect> {
        ephervex_server::check_property_value(key, value)?;
        let (_claim, record, running) = self.claim_server_for_properties(id)?;
        let values = [(key.to_owned(), value.to_owned())];
        if running {
            save_while_running(&record.root, &server_properties_path(&record), &values)?;
            return Ok(PropertiesTakeEffect::Restart);
        }
        rewrite_stopped_properties(&record, None, &values)?;
        Ok(PropertiesTakeEffect::NextStart)
    }

    pub fn set_server_network(
        &self,
        id: ServerId,
        network: ServerNetworkSettings,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        let (claim, record) = self.claim_stopped_server(id)?;
        self.commit_stopped_network(&claim, record, network)
    }

    /// Applies the network settings and the given property values as one
    /// change: one claim, one validated write of `server.properties` and one
    /// registry commit. A refused value or a failed commit leaves the file and
    /// the stored network settings as they were.
    ///
    /// A running server keeps the network settings it started with, so they
    /// must be the stored ones; the values are saved for its restart, which
    /// stays the caller's to ask for.
    pub fn set_server_properties(
        &self,
        id: ServerId,
        network: ServerNetworkSettings,
        values: &[(String, String)],
    ) -> CoreResult<SavedServerProperties> {
        for (key, value) in values {
            ephervex_server::check_property_value(key, value)?;
        }
        let (claim, mut record, running) = self.claim_server_for_properties(id)?;
        let requested = network_properties(&network)?;
        requested.validate()?;
        if running {
            if requested != network_properties(&record.network)? {
                return Err(ephervex_server::ServerError::NetworkChangeWhileRunning.into());
            }
            save_while_running(&record.root, &server_properties_path(&record), values)?;
            return Ok(SavedServerProperties {
                record,
                takes_effect: PropertiesTakeEffect::Restart,
            });
        }
        let backup = rewrite_stopped_properties(&record, Some(&network), values)?;
        let previous = record.clone();
        record.network = network;
        let committed = self.commit_or_restore_properties(&claim, &mut record, &backup)?;
        self.sync_linked_server_list(&committed.record, Some(&previous));
        Ok(SavedServerProperties {
            record: committed.record,
            takes_effect: PropertiesTakeEffect::NextStart,
        })
    }

    /// Claims a server whose properties can change now: one that is stopped,
    /// or whose process runs under an Ephervex supervisor, which writes them
    /// again before it starts the next one. Reports whether it runs.
    fn claim_server_for_properties(
        &self,
        id: ServerId,
    ) -> CoreResult<(ephervex_storage::HostClaim, ServerRecord, bool)> {
        let claim = self
            .registry()
            .claim_host(ephervex_storage::RecordRef::Server(id))?;
        let record = self.canonical_server_for_mutation(id)?;
        let running = match classify_runtime(&record.root)? {
            RuntimeClassification::Controlled { child: Some(_), .. } => true,
            runtime if !runtime.may_be_running() => false,
            _ => return Err(ephervex_server::ServerError::PropertiesChangeUnavailable.into()),
        };
        Ok((claim, record, running))
    }

    /// Applies only the given network options to the stored settings. Options
    /// left unset keep their stored values.
    pub fn update_server_network(
        &self,
        id: ServerId,
        change: &ServerNetworkChange,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        let (claim, record) = self.claim_stopped_server(id)?;
        let network = change.applied_to(&record.network)?;
        self.commit_stopped_network(&claim, record, network)
    }

    fn commit_stopped_network(
        &self,
        claim: &ephervex_storage::HostClaim,
        mut record: ServerRecord,
        network: ServerNetworkSettings,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        network_properties(&network)?.validate()?;
        let backup = rewrite_stopped_properties(&record, Some(&network), &[])?;
        let previous = record.clone();
        record.network = network;
        let committed = self.commit_or_restore_properties(claim, &mut record, &backup)?;
        self.sync_linked_server_list(&committed.record, Some(&previous));
        Ok(committed)
    }

    /// Commits the record after `server.properties` was rewritten. A failed
    /// commit puts the file back so it keeps agreeing with the stored settings.
    fn commit_or_restore_properties(
        &self,
        claim: &ephervex_storage::HostClaim,
        record: &mut ServerRecord,
        backup: &PropertiesBackup,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        match self
            .registry_for_services()
            .update_server_committed_claimed(record, claim)
        {
            Ok(committed) => Ok(committed),
            Err(error) => {
                if let Err(restore) = backup.restore() {
                    tracing::warn!(%restore, "server.properties was not restored");
                }
                Err(error.into())
            }
        }
    }

    /// Replaces a server's own Java pin and leaves its JVM settings as they
    /// are, both read from the record its claim holds, so a JVM change made
    /// meanwhile from elsewhere is never written back over. `None` follows the
    /// global setting again. A relative path is stored as an absolute one.
    pub fn set_server_java_override(
        &self,
        id: ServerId,
        java_override: Option<JavaOverride>,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        let java_override = crate::app::normalized_java_override(java_override)?;
        let (claim, mut record) = self.claim_stopped_server(id)?;
        record.java_override = java_override;
        Ok(self
            .registry_for_services()
            .update_server_committed_claimed(&mut record, &claim)?)
    }

    /// Lets the user change and remove the mods a pack declared for this
    /// server, or stops letting them, as [`App::set_allow_pack_mod_version_changes`]
    /// does for a client. Available while the server runs, for the same reason:
    /// it decides what the mod list offers, and the files it unlocks are read
    /// at the next start.
    pub fn set_server_allow_pack_mod_version_changes(
        &self,
        id: ServerId,
        allow: bool,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        let claim = self
            .registry_for_services()
            .claim_host(ephervex_storage::RecordRef::Server(id))?;
        let mut record = self.canonical_server_for_mutation(id)?;
        record.allow_pack_mod_version_changes = allow;
        Ok(self
            .registry_for_services()
            .update_server_committed_claimed(&mut record, &claim)?)
    }

    /// Replaces a server's own JVM settings and leaves its Java pin as it is,
    /// both read from the record its claim holds, so a Java change made
    /// meanwhile from elsewhere is never written back over. `None` follows the
    /// global settings again.
    pub fn set_server_jvm_settings(
        &self,
        id: ServerId,
        jvm_override: Option<JvmSettings>,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        let (claim, mut record) = self.claim_stopped_server(id)?;
        self.validate_jvm_override(jvm_override.as_ref())?;
        record.jvm_override = jvm_override;
        Ok(self
            .registry_for_services()
            .update_server_committed_claimed(&mut record, &claim)?)
    }

    /// Replaces the server-specific Java and JVM overrides as one canonical
    /// metadata mutation. `None` restores the corresponding global setting.
    /// A relative Java path is stored as an absolute one.
    pub fn set_server_runtime_settings(
        &self,
        id: ServerId,
        java_override: Option<JavaOverride>,
        jvm_override: Option<JvmSettings>,
    ) -> CoreResult<ServerCommit<ServerRecord>> {
        let java_override = crate::app::normalized_java_override(java_override)?;
        let (claim, mut record) = self.claim_stopped_server(id)?;
        self.validate_jvm_override(jvm_override.as_ref())?;
        record.java_override = java_override;
        record.jvm_override = jvm_override;
        Ok(self
            .registry_for_services()
            .update_server_committed_claimed(&mut record, &claim)?)
    }

    #[must_use]
    pub fn server_eula_status(&self) -> EulaStatus {
        EulaStatus::from_record(&EulaConsentRecord {
            accepted: self.config().eula.accepted,
            accepted_at: self.config().eula.accepted_at.clone(),
            reference: self.config().eula.reference.clone(),
        })
    }

    pub fn accept_server_eula(&mut self) -> CoreResult<EulaStatus> {
        let accepted = accepted_record(Utc::now());
        self.mutate_config(|config| {
            config.eula.accepted = accepted.accepted;
            config.eula.accepted_at = accepted.accepted_at;
            config.eula.reference = accepted.reference;
        })?;
        Ok(self.server_eula_status())
    }

    pub fn revoke_server_eula(&mut self) -> CoreResult<()> {
        let revoked = revoked_record();
        self.mutate_config(|config| {
            config.eula.accepted = revoked.accepted;
            config.eula.accepted_at = revoked.accepted_at;
            config.eula.reference = revoked.reference;
        })
    }

    /// Starts in the foreground and retains ownership of stdin and signals.
    pub async fn start_server(
        &self,
        id: ServerId,
        explicit_java: Option<PathBuf>,
        observer: &ServerObserver,
    ) -> CoreResult<ephervex_server::ServerExit> {
        let prepared = self
            .prepare_server_start(id, explicit_java, observer, &CancellationToken::new())
            .await?;
        Self::run_prepared_server(prepared, observer, Hosting::Attached).await
    }

    /// Starts in the foreground like [`App::start_server`], and ends the start
    /// when `cancel` fires.
    ///
    /// Canceled while preparing, nothing was started and the start fails with a
    /// cancellation. Canceled once the server runs, the server is stopped
    /// gracefully (killed only if it will not stop) and the result describes how
    /// it ended, with `stop_requested` set.
    pub async fn start_server_until_canceled(
        &self,
        id: ServerId,
        explicit_java: Option<PathBuf>,
        observer: &ServerObserver,
        cancel: &CancellationToken,
    ) -> CoreResult<ephervex_server::ServerExit> {
        self.start_server_hosted(id, explicit_java, observer, cancel, Hosting::Attached)
            .await
    }

    /// Starts like [`App::start_server_until_canceled`], with the supervisor
    /// running where `hosting` says.
    ///
    /// A [`Hosting::Detached`] server is supervised by a runner process of its
    /// own. This call still returns when the server ends and still stops it
    /// when `cancel` fires, but dropping the call, or ending this process, leaves
    /// the server running under its runner.
    pub async fn start_server_hosted(
        &self,
        id: ServerId,
        explicit_java: Option<PathBuf>,
        observer: &ServerObserver,
        cancel: &CancellationToken,
        hosting: Hosting,
    ) -> CoreResult<ephervex_server::ServerExit> {
        let prepared = Self::unless_canceled(
            self.prepare_server_start(id, explicit_java, observer, cancel),
            observer,
            cancel,
        )
        .await?;
        Self::supervise_until_canceled(id, prepared, observer, cancel, hosting).await
    }

    /// Starts a server under a runner of its own and returns once its process
    /// is running.
    ///
    /// Nothing about the server depends on this call, this process, or its
    /// runtime afterwards: the runner keeps supervising it, and any later
    /// Ephervex process controls it through its channel and reads its output
    /// from the capture. `observer` receives the events until the process
    /// is running.
    pub async fn start_server_detached(
        &self,
        id: ServerId,
        explicit_java: Option<PathBuf>,
        observer: &ServerObserver,
        cancel: &CancellationToken,
    ) -> CoreResult<DetachedServer> {
        let prepared = Self::unless_canceled(
            self.prepare_server_start(id, explicit_java, observer, cancel),
            observer,
            cancel,
        )
        .await?;
        let (tap, mut events) = ServerObserver::channel();
        let mut run = tokio::spawn(async move {
            Self::run_prepared_server(prepared, &tap, Hosting::Detached).await
        });
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Some(ephervex_server::ServerEvent::Started { pid }) => {
                        observer.emit(ephervex_server::ServerEvent::Started { pid });
                        // The runner outlives the relay; closing the pipe is
                        // all that ending the relay does to it.
                        run.abort();
                        return Ok(DetachedServer { pid });
                    }
                    Some(other) => observer.emit(other),
                    None => {}
                },
                ended = &mut run => {
                    // Whatever the run emitted before it ended is still queued.
                    while let Ok(event) = events.try_recv() {
                        observer.emit(event);
                    }
                    return match ended {
                        Ok(Ok(_)) => Err(ephervex_server::ServerError::HostedRun {
                            detail: "the server ended before it finished starting".to_owned(),
                        }
                        .into()),
                        Ok(Err(error)) => Err(error),
                        Err(_) => Err(crate::connection::ConnectError::SupervisorLost {
                            server: id,
                        }
                        .into()),
                    };
                }
            }
        }
    }

    /// Drops an unfinished preparation when `cancel` fires, so nothing starts.
    async fn unless_canceled(
        preparation: impl std::future::Future<Output = CoreResult<PreparedServerStart>>,
        observer: &ServerObserver,
        cancel: &CancellationToken,
    ) -> CoreResult<PreparedServerStart> {
        tokio::select! {
            prepared = preparation => prepared,
            () = cancel.cancelled() => {
                observer.emit(ephervex_server::ServerEvent::Finished { exit: None });
                Err(ephervex_server::ServerError::StartCanceled.into())
            }
        }
    }

    async fn supervise_until_canceled(
        id: ServerId,
        prepared: PreparedServerStart,
        observer: &ServerObserver,
        cancel: &CancellationToken,
        hosting: Hosting,
    ) -> CoreResult<ephervex_server::ServerExit> {
        let root = prepared.root.clone();
        let supervised_observer = observer.clone();
        let mut supervisor = tokio::spawn(async move {
            Self::run_prepared_server(prepared, &supervised_observer, hosting).await
        });
        let ended = tokio::select! {
            ended = &mut supervisor => Some(ended),
            () = cancel.cancelled() => None,
        };
        let ended = match ended {
            Some(ended) => Some(ended),
            None => {
                crate::connection::stop_started_server(&root, supervisor, &CancellationToken::new())
                    .await
            }
        };
        match ended {
            Some(Ok(exit)) => exit,
            Some(Err(_)) | None => {
                Err(crate::connection::ConnectError::SupervisorLost { server: id }.into())
            }
        }
    }

    pub(super) async fn prepare_server_start(
        &self,
        id: ServerId,
        explicit_java: Option<PathBuf>,
        observer: &ServerObserver,
        cancel: &CancellationToken,
    ) -> CoreResult<PreparedServerStart> {
        // Created before the span so every line the preparation logs carries
        // its id. Downloads the preparation makes report through the observer.
        let reporter = OperationReporter::new(
            "operation-starting-server",
            true,
            std::sync::Arc::new(ServerDownloadProgress {
                observer: observer.clone(),
            }),
        );
        let result = self
            .prepare_server_start_operation(id, explicit_java, observer, cancel, &reporter)
            .await;
        if result.is_err() {
            observer.emit(ephervex_server::ServerEvent::Finished { exit: None });
        }
        result
    }

    #[tracing::instrument(
        name = "prepare_server_start",
        skip(self, explicit_java, observer, cancel, reporter),
        fields(server = %id, operation = %reporter.id())
    )]
    async fn prepare_server_start_operation(
        &self,
        id: ServerId,
        explicit_java: Option<PathBuf>,
        observer: &ServerObserver,
        cancel: &CancellationToken,
        reporter: &OperationReporter,
    ) -> CoreResult<PreparedServerStart> {
        let operation = reporter.id();
        observer.emit(ephervex_server::ServerEvent::Preparing { operation });
        // Begun so downloads reported under it read as running, not queued.
        reporter.begin_stage("operation-stage-preparing-environment".to_owned());

        // Held until the supervisor owns the runtime lock, which is the first
        // thing that keeps another change out once the files below are written.
        let (claim, mut record) = self.claim_stopped_server(id)?;
        let launch = record
            .installation
            .launch()
            .ok_or(ephervex_server::ServerError::NotInstalled)?
            .clone();
        let eula = self.server_eula_status();
        eula.require_valid()?;
        let server_dir = ephervex_storage::metadata::server_game_dir(&record.root);
        merge_network_file(&server_dir.join(SERVER_PROPERTIES_FILE), &record.network)?;
        let incompatible_profile = record.operator_setup.as_ref().is_some_and(|setup| {
            setup.profile.as_ref().is_some_and(|profile| {
                !operator_profile_matches_network(profile.identity, &record.network)
            })
        });
        let needs_profile = record
            .operator_setup
            .as_ref()
            .is_some_and(|setup| setup.profile.is_none() || incompatible_profile);
        if needs_profile {
            let profile = self.default_operator_profile(&record.network);
            let should_persist = profile.is_some() || incompatible_profile;
            if let Some(setup) = record.operator_setup.as_mut() {
                setup.profile = profile;
            }
            if should_persist {
                let _commit = self
                    .registry_for_services()
                    .update_server_committed_claimed(&mut record, &claim)?;
            }
        }
        materialize_operator_setup(&server_dir, &record.network, record.operator_setup.as_ref())?;
        materialize_eula_file(&server_dir.join(EULA_FILE), &eula)?;
        emit_network_advisories(&record.network, observer)?;
        if explicit_java.is_none() {
            self.replace_vulnerable_java_for_start(id, &mut record, &claim, reporter, cancel)
                .await?;
        }
        let java = self
            .plan_java_for_host(
                crate::InstalledHost::Server(id),
                &JavaPlanRequest {
                    target: JavaTarget::Server(id),
                    explicit_path: explicit_java,
                    install_if_missing: true,
                    cancel: cancel.clone(),
                    reporter: Some(reporter.clone()),
                },
            )
            .await?;
        for advisory in self.java_advisories(&java.runtime) {
            observer.emit(ephervex_server::ServerEvent::Warning(
                ServerWarning::VulnerableJava {
                    advisory: advisory.advisory.title(),
                    version: java.runtime.version_string.clone(),
                    fixed_in: advisory.fixed_in.map(|fixed| fixed.to_string()),
                    mitigation: advisory
                        .advisory
                        .mitigation
                        .iter()
                        .map(|argument| (*argument).to_owned())
                        .collect(),
                },
            ));
        }
        let command = build_server_command(&server_dir, &launch, &java);
        record.last_started_at = Some(Utc::now());
        let _commit = self
            .registry_for_services()
            .update_server_committed_claimed(&mut record, &claim)?;
        Ok(PreparedServerStart {
            command,
            root: record.root,
            capture: self.paths().server_capture_dir(id),
            operation,
            claim: Some(claim),
            history: Some(ServerHistory {
                paths: self.paths().clone(),
                id,
                address: format!("localhost:{}", record.network.port),
            }),
        })
    }

    /// Replaces an affected managed runtime before a start plans its Java. The
    /// start holds the server's claim, so the server's own setting is written
    /// under it into the record the start keeps.
    async fn replace_vulnerable_java_for_start(
        &self,
        id: ServerId,
        record: &mut ServerRecord,
        claim: &ephervex_storage::HostClaim,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<()> {
        let services = self.registry_for_services();
        let mut own_pin = |java: &JavaOverride| -> CoreResult<()> {
            let previous = record.java_override.replace(java.clone());
            if let Err(error) = services.update_server_committed_claimed(record, claim) {
                // Not saved, so a later write of this record must not save it.
                record.java_override = previous;
                return Err(error.into());
            }
            Ok(())
        };
        self.replace_vulnerable_java_before_launch(
            crate::InstalledHost::Server(id),
            &mut own_pin,
            reporter,
            cancel,
        )
        .await
    }

    pub(super) async fn run_prepared_server(
        prepared: PreparedServerStart,
        observer: &ServerObserver,
        hosting: Hosting,
    ) -> CoreResult<ephervex_server::ServerExit> {
        let operation = prepared.operation;
        let history = prepared.history.clone();
        // The run reports to its own observer, which passes everything on and
        // notes in the history the moment the server really started.
        let (supervised, forwarding) = match history.clone() {
            Some(history) => {
                let (supervised, task) = recording_observer(observer, history);
                (supervised, Some(task))
            }
            None => (observer.clone(), None),
        };
        let exit = match hosting {
            Hosting::Attached => {
                ServerSupervisor::run_holding(
                    prepared.claim,
                    &prepared.command,
                    &prepared.root,
                    &prepared.capture,
                    &supervised,
                )
                .await
            }
            Hosting::Detached => {
                let spec = crate::runner::ServerRunnerSpec {
                    command: prepared.command,
                    server_root: prepared.root,
                    capture_directory: prepared.capture,
                };
                match crate::runner::runner_executable() {
                    Ok(executable) => {
                        crate::runner::run_server(&executable, &spec, prepared.claim, &supervised)
                            .await
                    }
                    Err(error) => Err(ephervex_server::ServerError::HostedRun {
                        detail: format!("the running executable could not be found: {error}"),
                    }),
                }
            }
        };
        // Everything the run reported reaches the observer before the run is
        // said to be finished.
        drop(supervised);
        if let Some(task) = forwarding {
            let _ = task.await;
        }
        if let (Some(history), Ok(exit)) = (&history, &exit) {
            let subject = exit.code.map_or_else(
                || {
                    exit.signal
                        .map_or_else(|| "unknown".to_owned(), |signal| format!("signal:{signal}"))
                },
                |code| code.to_string(),
            );
            history.record(ephervex_storage::HostEventKind::ServerStopped, &subject);
        }
        match &exit {
            Ok(exit) => {
                tracing::info!(%operation, code = ?exit.code, signal = ?exit.signal, "server exited");
            }
            Err(error) => tracing::warn!(%operation, %error, "server supervision failed"),
        }
        observer.emit(ephervex_server::ServerEvent::Finished {
            exit: exit.as_ref().ok().copied(),
        });
        Ok(exit?)
    }

    pub async fn stop_server(&self, id: ServerId) -> CoreResult<ControlResponse> {
        let record = self.server(id)?;
        Ok(send_control(&record.root, &ControlAction::Stop).await?)
    }

    pub async fn restart_server(&self, id: ServerId) -> CoreResult<ControlResponse> {
        let record = self.server(id)?;
        Ok(send_control(&record.root, &ControlAction::Restart).await?)
    }

    /// Stops a server through its supervisor and kills it when it will not
    /// stop, for a caller whose own runtime is about to end.
    pub async fn stop_server_or_kill(&self, id: ServerId) -> CoreResult<()> {
        let record = self.server(id)?;
        stop_then_kill(&record, true).await
    }

    pub async fn kill_server(&self, id: ServerId) -> CoreResult<ControlResponse> {
        let record = self.server(id)?;
        Ok(send_control(&record.root, &ControlAction::Kill).await?)
    }

    pub async fn send_server_console(
        &self,
        id: ServerId,
        command: String,
    ) -> CoreResult<ControlResponse> {
        let record = self.server(id)?;
        Ok(send_control(&record.root, &ControlAction::Console(command)).await?)
    }

    /// What the server's latest run reported about itself on its console.
    ///
    /// Read from the captured output, so it holds for a server whichever
    /// process runs it and for a run that has ended.
    pub fn server_statistics(&self, id: ServerId) -> CoreResult<ServerStatistics> {
        let snapshot = self.server_latest_run_output(id, STATISTICS_CAPTURE_LINES)?;
        Ok(ServerStatistics::from_lines(&snapshot.lines))
    }

    /// The console command that makes a server report its tick rate, or
    /// `None` when its version has none to ask.
    ///
    /// A selection this build cannot rank gets no command rather than a
    /// guessed one.
    pub fn server_tick_rate_command(&self, id: ServerId) -> CoreResult<Option<&'static str>> {
        let record = self.server(id)?;
        Ok(tick_rate_command(
            record.loader.kind,
            &record.minecraft_version,
        ))
    }

    /// Asks a running server to report its players and, where its version has
    /// a command for it, its tick rate. The answers arrive on the console and
    /// are read back by [`Self::server_statistics`].
    pub async fn request_server_statistics(&self, id: ServerId) -> CoreResult<()> {
        let record = self.server(id)?;
        let tick_rate = tick_rate_command(record.loader.kind, &record.minecraft_version);
        for command in ["list"].into_iter().chain(tick_rate) {
            send_control(&record.root, &ControlAction::Console(command.to_owned())).await?;
        }
        Ok(())
    }

    /// The server's operators as `ops.json` holds them, for display. The file
    /// is only read: Minecraft owns it while the server runs, and changes go
    /// through the `op` and `deop` console commands.
    pub fn server_operators(&self, id: ServerId) -> CoreResult<OperatorListing> {
        use std::io::Read as _;

        let record = self.server(id)?;
        let path = ephervex_storage::metadata::server_game_dir(&record.root).join(OPERATORS_FILE);
        let io_error = |source| ephervex_server::ServerError::Io {
            path: path.clone(),
            source,
        };
        let file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(OperatorListing::default());
            }
            Err(source) => return Err(io_error(source).into()),
        };
        let mut text = String::new();
        file.take(OPERATORS_FILE_LIMIT_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(io_error)?;
        if text.len() as u64 > OPERATORS_FILE_LIMIT_BYTES {
            return Err(io_error(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "the operator list is too large to show",
            ))
            .into());
        }
        let document = OperatorsDocument::parse(&text).map_err(|source| {
            io_error(std::io::Error::new(std::io::ErrorKind::InvalidData, source))
        })?;
        Ok(document.listing())
    }

    pub fn recover_server_runtime(&self, id: ServerId) -> CoreResult<()> {
        let record = self.server(id)?;
        Ok(clear_stale_runtime(&record.root)?)
    }

    /// The newest `limit` captured lines across every retained run.
    pub fn server_output(&self, id: ServerId, limit: usize) -> CoreResult<CaptureSnapshot> {
        let record = self.server(id)?;
        read_capture_snapshot(
            &self.paths().server_capture_dir(record.id),
            limit,
            CaptureScope::Retained,
        )
    }

    /// The newest `limit` captured lines since the server was last started or
    /// restarted, leaving out the runs before it.
    pub fn server_latest_run_output(
        &self,
        id: ServerId,
        limit: usize,
    ) -> CoreResult<CaptureSnapshot> {
        let record = self.server(id)?;
        read_capture_snapshot(
            &self.paths().server_capture_dir(record.id),
            limit,
            CaptureScope::LatestRun,
        )
    }

    /// Why a server stopped, when its runtime could not load its code: the
    /// JVM printed `java.lang.UnsupportedClassVersionError` in the latest run.
    ///
    /// `exit` is how that run ended and `explicit_java` the runtime it was
    /// started with when one was given for that start alone. A run stopped on
    /// request, or one that finished starting and exited cleanly, explains
    /// nothing. Otherwise the end of the run's capture is read. The runtime is
    /// named only when it agrees with what the JVM printed, so a setting that
    /// changed since the run cannot be presented as the runtime that failed.
    pub async fn server_java_failure(
        &self,
        id: ServerId,
        exit: &ephervex_server::ServerExit,
        explicit_java: Option<&Path>,
    ) -> CoreResult<Option<crate::JavaRuntimeFailure>> {
        let clean = exit.finished_starting && exit.code == Some(0);
        if exit.stop_requested || clean {
            return Ok(None);
        }
        let output = self.server_latest_run_output(id, SERVER_FAILURE_LINES)?;
        // Most failed runs have nothing to do with Java, and finding the
        // runtime costs a status check, so the output is read for the JVM's
        // message first.
        let lines = || output.lines.iter().map(|line| line.text.as_str());
        if crate::java_failure::first_class_version_mismatch(lines()).is_none() {
            return Ok(None);
        }
        let host = crate::InstalledHost::Server(id);
        let attempted = match explicit_java {
            Some(path) => self
                .test_java_runtime(path)
                .await
                .ok()
                .map(|runtime| crate::JavaRuntimeSummary::of_runtime(&runtime)),
            None => self
                .host_java_status(host)
                .await
                .ok()
                .and_then(|status| status.runtime().cloned()),
        };
        Ok(self.java_runtime_failure(host, attempted, lines()).await)
    }

    /// Reads the captured output of a server's latest run, whichever process
    /// supervises the server, followed by the lines in `unsaved`. With a
    /// `query`, covers only the lines that hold it.
    pub fn server_console_scanner(
        &self,
        id: ServerId,
        unsaved: &UnsavedOutput,
        query: Option<&str>,
    ) -> CoreResult<LogScanner> {
        let record = self.server(id)?;
        Ok(LogScanner::capture(
            self.paths().server_capture_dir(record.id),
            unsaved.clone(),
            query,
        ))
    }

    pub(super) fn canonical_server_for_mutation(&self, id: ServerId) -> CoreResult<ServerRecord> {
        let indexed = self.server(id)?;
        if duplicate_server_roots(self, id).len() > 1 {
            return Err(ephervex_server::ServerError::PersistenceUnhealthy {
                reason: "several roots claim this server id",
            }
            .into());
        }
        if !indexed.root.is_dir() {
            return Err(RegistryError::RootMissing { path: indexed.root }.into());
        }
        Ok(self.registry().current_server(id)?)
    }

    /// The server a deletion acts on.
    ///
    /// A server whose root holds another server's metadata cannot be changed,
    /// but it can be forgotten with its files kept: the record then comes from
    /// the index and that metadata is not used. Deleting its files is refused,
    /// because the directory is not verifiably this server's.
    pub(super) fn server_for_deletion(
        &self,
        id: ServerId,
        files: FileDisposition,
    ) -> CoreResult<ServerRecord> {
        match self.canonical_server_for_mutation(id) {
            Err(error) if files == FileDisposition::Keep && error.is_foreign_host_metadata() => {
                self.server(id)
            }
            result => result,
        }
    }

    /// Records `reason` on a server's canonical metadata.
    ///
    /// Callers sit on recovery paths and decide what a refusal means for the
    /// result they already hold, so this reports one rather than replacing the
    /// canonical file with the index copy.
    pub(super) fn add_server_attention(
        &self,
        id: ServerId,
        reason: AttentionReason,
    ) -> CoreResult<()> {
        // Claimed before the record is read, so a move cannot carry the server
        // away between the read and the write.
        let claim = self
            .registry_for_services()
            .claim_host(ephervex_storage::RecordRef::Server(id))?;
        let mut record = self.canonical_server_for_mutation(id)?;
        record.add_attention(reason);
        self.registry_for_services()
            .update_server_committed_claimed(&mut record, &claim)?;
        Ok(())
    }

    pub(super) fn server_connection_target(
        record: &ServerRecord,
    ) -> CoreResult<ephervex_model::ConnectionTarget> {
        Ok(network_properties(&record.network)?.connection_target()?)
    }

    /// Adds or updates `record`'s entry in its linked client's
    /// `servers.dat`, so the client's own Multiplayer screen already names
    /// this exact server without anyone typing its address in by hand.
    ///
    /// `previous` is the record before the change being synced, so an entry
    /// the game has rewritten without its tag is still found by the name and
    /// address it showed. If the change moved the server to another client, or
    /// unlinked it, the entry is removed from the client it left.
    ///
    /// A no-op for a standalone server, or one whose client cannot currently
    /// be read: there is nothing to update against. Never fails the caller;
    /// see [`crate::linked_server_list`].
    pub(super) fn sync_linked_server_list(
        &self,
        record: &ServerRecord,
        previous: Option<&ServerRecord>,
    ) {
        if let Some(previous) = previous
            && previous.linked_client_id.is_some()
            && previous.linked_client_id != record.linked_client_id
        {
            self.forget_linked_server_list_entry(previous);
        }
        let Some(client_id) = record.linked_client_id else {
            return;
        };
        let Ok(client) = self.client(client_id) else {
            return;
        };
        let Some(current) = Self::listed_server(record) else {
            return;
        };
        let previous = previous
            .filter(|previous| previous.linked_client_id == record.linked_client_id)
            .and_then(Self::listed_server);
        let game_dir = ephervex_storage::metadata::client_game_dir(&client.root);
        crate::linked_server_list::sync_entry(&game_dir, record.id, &current, previous.as_ref());
    }

    /// Re-syncs the entry of every server linked to `client`, for a client
    /// whose `servers.dat` was replaced wholesale.
    pub(super) fn sync_linked_server_lists_of_client(&self, client: InstanceId) {
        let Ok(servers) = self.list_servers() else {
            return;
        };
        for server in servers
            .iter()
            .filter(|server| server.linked_client_id == Some(client))
        {
            self.sync_linked_server_list(server, None);
        }
    }

    /// Removes `record`'s entry from its linked client's `servers.dat`, the
    /// counterpart to [`Self::sync_linked_server_list`] called when the
    /// server itself goes away.
    pub(super) fn forget_linked_server_list_entry(&self, record: &ServerRecord) {
        let Some(client_id) = record.linked_client_id else {
            return;
        };
        let Ok(client) = self.client(client_id) else {
            return;
        };
        let Some(listed) = Self::listed_server(record) else {
            return;
        };
        let game_dir = ephervex_storage::metadata::client_game_dir(&client.root);
        crate::linked_server_list::remove_entry(&game_dir, record.id, &listed);
    }

    fn listed_server(record: &ServerRecord) -> Option<crate::linked_server_list::ListedServer> {
        let target = Self::server_connection_target(record).ok()?;
        Some(crate::linked_server_list::ListedServer {
            name: record.name.clone(),
            address: target.to_string(),
        })
    }
}

fn normalize_launch(
    server_dir: &Path,
    launch: &ephervex_loaders::ServerLaunch,
) -> CoreResult<ServerLaunch> {
    let path = match launch {
        ephervex_loaders::ServerLaunch::Jar { jar } => jar,
        ephervex_loaders::ServerLaunch::ArgFile { file } => file,
    };
    let relative = path.strip_prefix(server_dir).map_err(|_| {
        CoreError::Server(ephervex_server::ServerError::Io {
            path: path.clone(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "loader returned a launch path outside the server directory",
            ),
        })
    })?;
    let path = ServerRelativePath::new(relative.to_path_buf()).map_err(|error| {
        let detail = error.to_string();
        CoreError::Server(ephervex_server::ServerError::Io {
            path: error.path,
            source: std::io::Error::new(std::io::ErrorKind::InvalidData, detail),
        })
    })?;
    Ok(match launch {
        ephervex_loaders::ServerLaunch::Jar { .. } => ServerLaunch::Jar { path },
        ephervex_loaders::ServerLaunch::ArgFile { .. } => ServerLaunch::ArgFile { path },
    })
}

/// Refuses an archive the install would refuse, or one built for a different
/// selection, before any expensive work starts.
///
/// Java probing and a loader installation take minutes and megabytes. Checking
/// the archive first means "that file is not a readable ZIP" or "an entry name
/// is unsafe" is answered in milliseconds, which is the same reason
/// `linked_server_recipe` validates a recipe before this point.
///
/// The selection is never adjusted to fit the archive (ADR 0024): a server whose
/// recorded loader cannot load the archive's mods would install and start
/// without them, so a disagreement is refused for a linked and a standalone
/// server alike.
fn validate_server_archive(
    archive: &Path,
    minecraft: &str,
    loader: &ephervex_model::LoaderSelection,
) -> CoreResult<()> {
    let evidence =
        ephervex_pack::validate_server_pack(archive, ephervex_pack::ExtractionLimits::default())?;
    if let Some(conflict) =
        ServerArchiveEvidence::from_archive(&evidence).conflict(minecraft, loader)
    {
        return Err(CoreError::ServerArchiveDisagrees {
            archive: archive.to_path_buf(),
            conflict,
        });
    }
    Ok(())
}

fn add_unknown_attention(record: &mut ServerRecord, paths: Vec<PathBuf>) {
    for path in paths {
        record.add_attention(AttentionReason::UnknownServerApplicability(
            path.to_string_lossy().into_owned(),
        ));
    }
}

/// A partial change to a server's network settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerNetworkChange {
    pub online_mode: Option<bool>,
    pub access: Option<NetworkAccess>,
    pub port: Option<u16>,
    /// Requires the resulting access to be [`NetworkAccess::Custom`].
    pub bind_address: Option<String>,
}

impl ServerNetworkChange {
    fn applied_to(&self, current: &ServerNetworkSettings) -> CoreResult<ServerNetworkSettings> {
        let access = self.access.unwrap_or(current.access);
        let bind_address = match (access, &self.bind_address) {
            (NetworkAccess::Custom, Some(address)) => Some(address.clone()),
            (NetworkAccess::Custom, None) => current.bind_address.clone(),
            (_, Some(_)) => {
                return Err(ephervex_server::ServerError::InvalidProperty {
                    key: "server-ip".to_owned(),
                    reason: "a bind address requires custom access",
                }
                .into());
            }
            (_, None) => None,
        };
        Ok(ServerNetworkSettings {
            online_mode: self.online_mode.unwrap_or(current.online_mode),
            access,
            port: self.port.unwrap_or(current.port),
            bind_address,
        })
    }
}

fn network_properties(settings: &ServerNetworkSettings) -> CoreResult<NetworkProperties> {
    let bind = match settings.access {
        NetworkAccess::Localhost => ServerBind::Localhost,
        NetworkAccess::Lan => ServerBind::AllInterfaces,
        NetworkAccess::Custom => {
            let address = settings.bind_address.as_deref().ok_or_else(|| {
                ephervex_server::ServerError::InvalidProperty {
                    key: "server-ip".to_owned(),
                    reason: "a custom bind requires an IP address",
                }
            })?;
            if address.contains(['\0', '\n', '\r']) {
                return Err(ephervex_server::ServerError::InvalidProperty {
                    key: "server-ip".to_owned(),
                    reason: "addresses must be single-line",
                }
                .into());
            }
            ServerBind::Custom(address.parse::<IpAddr>().map_err(|_| {
                ephervex_server::ServerError::InvalidProperty {
                    key: "server-ip".to_owned(),
                    reason: "custom bind address is not a valid IP address",
                }
            })?)
        }
    };
    Ok(NetworkProperties {
        online_mode: settings.online_mode,
        bind,
        port: settings.port,
    })
}

const fn bind_address(bind: &ServerBind) -> IpAddr {
    match bind {
        ServerBind::Localhost => IpAddr::V4(Ipv4Addr::LOCALHOST),
        ServerBind::AllInterfaces => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        ServerBind::Custom(address) => *address,
    }
}

fn select_available_port_with(
    address: IpAddr,
    start: u16,
    candidates: usize,
    is_assigned: impl Fn(u16) -> bool,
    mut try_bind: impl FnMut(SocketAddr) -> std::io::Result<()>,
) -> CoreResult<u16> {
    for offset in 0..candidates {
        let Some(port) = u16::try_from(offset)
            .ok()
            .and_then(|offset| start.checked_add(offset))
        else {
            break;
        };
        if port == 0 || is_assigned(port) {
            continue;
        }
        // The listener is deliberately dropped by the caller's bind check.
        // Another process can claim the port before Minecraft starts, so the
        // normal start-time advisory remains authoritative for that race.
        if try_bind(SocketAddr::new(address, port)).is_ok() {
            return Ok(port);
        }
    }
    Err(ephervex_server::ServerError::InvalidProperty {
        key: "server-port".to_owned(),
        reason: "no available port was found in the automatic search range",
    }
    .into())
}

/// The contents of `server.properties` before a save, kept so a failed save
/// can put them back.
struct PropertiesBackup {
    path: PathBuf,
    previous: Option<Vec<u8>>,
    /// The values a stopped save wrote into the file and stopped keeping, as
    /// `(server root, kept values)`.
    pending: Option<(PathBuf, PendingProperties)>,
}

impl PropertiesBackup {
    fn restore(&self) -> CoreResult<()> {
        if let Some((root, pending)) = &self.pending {
            pending.store(root)?;
        }
        match &self.previous {
            Some(bytes) => atomic_write(&self.path, bytes),
            None => match std::fs::remove_file(&self.path) {
                Err(source) if source.kind() != std::io::ErrorKind::NotFound => {
                    Err(ephervex_server::ServerError::Io {
                        path: self.path.clone(),
                        source,
                    }
                    .into())
                }
                _ => Ok(()),
            },
        }
    }
}

/// Gives a new server's file each default for a key it does not hold. A value
/// the file already has, such as one a pack's server files set, stays. A
/// default this build cannot vouch for, such as one a newer build stored or a
/// hand-edited one its key refuses, is left out rather than failing creation.
fn fill_property_defaults(path: &Path, defaults: &BTreeMap<String, String>) -> CoreResult<()> {
    let mut document = read_properties(path)?;
    let mut filled = false;
    for (key, value) in defaults {
        if document.get(key).is_some() {
            continue;
        }
        let Some(definition) = ephervex_server::property_definition(key) else {
            tracing::warn!(
                key,
                "a server.properties default for an unknown key was left out"
            );
            continue;
        };
        if definition.kind.check(value).is_err() {
            tracing::warn!(
                key,
                "a server.properties default its key refuses was left out"
            );
            continue;
        }
        if let Err(error) = document.set(key, &release_neutral_value(definition, value)) {
            tracing::warn!(key, %error, "a server.properties default was left out");
            continue;
        }
        filled = true;
    }
    if filled {
        atomic_write(path, document.render().as_bytes())?;
    }
    Ok(())
}

/// The value as every release reads it: a choice as its position, because
/// servers before Minecraft 1.14 read these keys only as numbers and replace
/// a name with their own default, while newer ones read both.
fn release_neutral_value(definition: &ephervex_server::PropertyDefinition, value: &str) -> String {
    match definition.kind {
        ephervex_server::PropertyValueKind::Choice(names) => names
            .iter()
            .position(|name| *name == value)
            .map_or_else(|| value.to_owned(), |position| position.to_string()),
        _ => value.to_owned(),
    }
}

/// Merges the network settings into the file. Returns the previous contents.
fn merge_network_file(
    path: &Path,
    network: &ServerNetworkSettings,
) -> CoreResult<PropertiesBackup> {
    let previous = existing_bytes(path)?;
    let mut document = read_properties(path)?;
    document.merge_network(&network_properties(network)?)?;
    atomic_write(path, document.render().as_bytes())?;
    Ok(PropertiesBackup {
        path: path.to_path_buf(),
        previous,
        pending: None,
    })
}

/// The file's contents, or `None` when there is no file.
fn existing_bytes(path: &Path) -> CoreResult<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ephervex_server::ServerError::Io {
            path: path.to_path_buf(),
            source,
        }
        .into()),
    }
}

/// Rewrites a stopped server's `server.properties`: first the values saved
/// while it last ran, which its next start would otherwise write over these,
/// then `network` and `values`. The saved values are no longer kept.
fn rewrite_stopped_properties(
    record: &ServerRecord,
    network: Option<&ServerNetworkSettings>,
    values: &[(String, String)],
) -> CoreResult<PropertiesBackup> {
    let path = server_properties_path(record);
    let _lock = PropertiesLock::acquire(&record.root)?;
    let pending = PendingProperties::read(&record.root)?;
    let previous = existing_bytes(&path)?;
    let mut document = read_properties(&path)?;
    pending.apply_to(&mut document)?;
    if let Some(network) = network {
        document.merge_network(&network_properties(network)?)?;
    }
    for (key, value) in values {
        document.set(key, value)?;
    }
    atomic_write(&path, document.render().as_bytes())?;
    let backup = PropertiesBackup {
        path,
        previous,
        pending: (!pending.is_empty()).then(|| (record.root.clone(), pending)),
    };
    if let Err(error) = PendingProperties::default().store(&record.root) {
        if let Err(restore) = backup.restore() {
            tracing::warn!(%restore, "server.properties was not restored");
        }
        return Err(error.into());
    }
    Ok(backup)
}

/// Forgets the values kept for a server's next start, for a change that
/// replaces the files they were saved into.
pub(crate) fn discard_kept_properties(root: &Path) -> CoreResult<()> {
    let _lock = PropertiesLock::acquire(root)?;
    Ok(PendingProperties::default().store(root)?)
}

/// The keys a controlled server has not read yet. Unreadable kept values are
/// reported by the start that would apply them, not here.
fn properties_awaiting_restart(root: &Path) -> Vec<String> {
    match PendingProperties::read(root) {
        Ok(pending) => pending.keys().map(str::to_owned).collect(),
        Err(error) => {
            tracing::warn!(%error, "kept server properties could not be read");
            Vec::new()
        }
    }
}

fn emit_network_advisories(
    network: &ServerNetworkSettings,
    observer: &ServerObserver,
) -> CoreResult<()> {
    emit_network_advisories_with(network, observer, |address| {
        TcpListener::bind(address).map(drop)
    })
}

fn emit_network_advisories_with(
    network: &ServerNetworkSettings,
    observer: &ServerObserver,
    check_port: impl FnOnce(SocketAddr) -> std::io::Result<()>,
) -> CoreResult<()> {
    let properties = network_properties(network)?;
    if properties.warns_about_offline_exposure() {
        observer.emit(ephervex_server::ServerEvent::Warning(
            ServerWarning::OfflineModeExposed,
        ));
    }
    let address = bind_address(&properties.bind);
    if let Err(error) = check_port(SocketAddr::new(address, properties.port)) {
        observer.emit(ephervex_server::ServerEvent::Warning(
            ServerWarning::PortUnavailable {
                address: address.to_string(),
                port: properties.port,
                detail: error.to_string(),
            },
        ));
    }
    Ok(())
}

/// The console command that reports a server's tick rate, by loader and
/// Minecraft version.
///
/// Forge and NeoForge answer `tps` under their own namespace, which NeoForge
/// moved from `forge` in 1.20.2. Vanilla reports it through `tick query` from
/// 1.20.3. Other versions have no command.
fn tick_rate_command(
    loader: ephervex_model::LoaderKind,
    minecraft_version: &str,
) -> Option<&'static str> {
    use ephervex_model::LoaderKind;

    let version = ephervex_minecraft::MinecraftVersionId::parse(minecraft_version);
    let at_least = |floor: &str| {
        version.at_least(&ephervex_minecraft::MinecraftVersionId::parse(floor)) == Some(true)
    };
    match loader {
        LoaderKind::NeoForge if at_least("1.20.2") => Some("neoforge tps"),
        LoaderKind::Forge | LoaderKind::NeoForge => Some("forge tps"),
        LoaderKind::Vanilla => at_least("1.20.3").then_some("tick query"),
    }
}

fn materialize_operator_setup(
    server_dir: &Path,
    network: &ServerNetworkSettings,
    setup: Option<&ServerOperatorSetup>,
) -> CoreResult<()> {
    let Some(setup) = setup else {
        return Ok(());
    };
    let Some(profile) = setup.profile.as_ref() else {
        return Ok(());
    };
    if !operator_profile_matches_network(profile.identity, network) {
        return Ok(());
    }
    let path = server_dir.join(OPERATORS_FILE);
    let mut document = match std::fs::read_to_string(&path) {
        Ok(text) => {
            OperatorsDocument::parse(&text).map_err(|source| ephervex_server::ServerError::Io {
                path: path.clone(),
                source: std::io::Error::new(std::io::ErrorKind::InvalidData, source),
            })?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => OperatorsDocument::default(),
        Err(source) => {
            return Err(ephervex_server::ServerError::Io {
                path: path.clone(),
                source,
            }
            .into());
        }
    };
    document.upsert(profile.id, &profile.name, setup.permission_level);
    let rendered = document
        .render()
        .map_err(|source| ephervex_server::ServerError::Io {
            path: path.clone(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidData, source),
        })?;
    atomic_write(&path, rendered.as_bytes())
}

const fn operator_profile_matches_network(
    identity: ServerOperatorIdentity,
    network: &ServerNetworkSettings,
) -> bool {
    matches!(
        (identity, network.online_mode),
        (ServerOperatorIdentity::Offline, false) | (ServerOperatorIdentity::Online, true)
    )
}

fn read_properties(path: &Path) -> CoreResult<PropertiesDocument> {
    Ok(read_properties_file(path)?)
}

fn atomic_write(path: &Path, body: &[u8]) -> CoreResult<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|source| ephervex_server::ServerError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temporary)
        .map_err(|source| ephervex_server::ServerError::Io {
            path: temporary.clone(),
            source,
        })?;
    file.write_all(body)
        .and_then(|()| file.sync_all())
        .map_err(|source| ephervex_server::ServerError::Io {
            path: temporary.clone(),
            source,
        })?;
    std::fs::rename(&temporary, path).map_err(|source| ephervex_server::ServerError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

fn ensure_empty_directory(path: &Path) -> CoreResult<()> {
    match std::fs::read_dir(path) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                Err(RegistryError::RootOccupied {
                    path: path.to_path_buf(),
                }
                .into())
            } else {
                Ok(())
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(storage_io(path, source)),
    }
}

/// How long a runtime may stay uncertain before it is believed. A server holds
/// its lock for a moment while it starts and while it stops.
pub(crate) const RUNTIME_SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

/// The runtime once a starting or stopping server has had a moment to settle.
pub(crate) fn settled_runtime(root: &Path) -> CoreResult<RuntimeClassification> {
    let deadline = std::time::Instant::now() + RUNTIME_SETTLE;
    loop {
        let runtime = classify_runtime(root)?;
        if !matches!(runtime, RuntimeClassification::UnknownRunning { .. })
            || std::time::Instant::now() >= deadline
        {
            return Ok(runtime);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Stops one server that has to go away. A clean stop is tried when `graceful`,
/// and one that is refused or runs out of time becomes a kill.
async fn stop_then_kill(record: &ServerRecord, graceful: bool) -> CoreResult<()> {
    if graceful
        && matches!(
            send_control(&record.root, &ControlAction::Stop).await,
            Ok(ControlResponse::Exited(_))
        )
    {
        return Ok(());
    }
    let outcome = send_control(&record.root, &ControlAction::Kill).await;
    if matches!(outcome, Ok(ControlResponse::Exited(_)))
        || !settled_runtime(&record.root)?.may_be_running()
    {
        return Ok(());
    }
    Err(CoreError::LinkedServerNotStopped {
        name: record.name.clone(),
        detail: match outcome {
            Ok(ControlResponse::Refused(reason) | ControlResponse::StartFailed(reason)) => reason,
            Ok(_) => "the server answered without stopping".to_owned(),
            Err(error) => error.to_string(),
        },
    })
}

/// Whether deleting a server's client may stop it: only through a supervisor
/// that answers. A server that may be running otherwise blocks the deletion.
#[must_use]
pub const fn stoppable_for_deletion(runtime: &RuntimeClassification) -> bool {
    runtime.is_controlled()
}

pub(crate) fn refuse_if_running(record: &ServerRecord) -> CoreResult<()> {
    if classify_runtime(&record.root)?.may_be_running() {
        return Err(ephervex_server::ServerError::AlreadyRunning.into());
    }
    Ok(())
}

fn build_server_command(
    server_dir: &Path,
    launch: &ServerLaunch,
    java: &crate::JavaPlan,
) -> ServerCommand {
    let mut arguments = vec![
        format!("-Xms{}M", java.jvm.min_memory_mib),
        format!("-Xmx{}M", java.jvm.max_memory_mib),
    ];
    arguments.extend(java.jvm.jvm_args.clone());
    match launch {
        ServerLaunch::Jar { path } => {
            arguments.push("-jar".to_owned());
            arguments.push(path.to_string());
        }
        ServerLaunch::ArgFile { path } => {
            arguments.push(format!("@{path}"));
        }
    }
    arguments.push("nogui".to_owned());
    ServerCommand {
        java: java.runtime.executable.clone(),
        arguments,
        working_directory: server_dir.to_path_buf(),
    }
}

fn server_properties_path(record: &ServerRecord) -> PathBuf {
    ephervex_storage::metadata::server_game_dir(&record.root).join(SERVER_PROPERTIES_FILE)
}

fn staging_root(final_root: &Path) -> PathBuf {
    final_root.with_file_name(format!(
        ".{}.staging-{}",
        final_root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("server"),
        Uuid::new_v4()
    ))
}

fn persistence_health(app: &App, record: &ServerRecord) -> ServerPersistenceHealth {
    if duplicate_server_roots(app, record.id).len() > 1 {
        return ServerPersistenceHealth::IdentityConflict;
    }
    if !record.root.is_dir() {
        return ServerPersistenceHealth::MissingRoot;
    }
    match ephervex_storage::metadata::read_server_metadata(&record.root) {
        Ok(canonical) if canonical.id != record.id => ServerPersistenceHealth::IdentityConflict,
        Ok(canonical) if canonical != *record => ServerPersistenceHealth::IndexOutOfSync,
        Ok(_) => ServerPersistenceHealth::Healthy,
        Err(MetadataError::Unreadable { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            ServerPersistenceHealth::MetadataMissing
        }
        Err(MetadataError::UnsupportedVersion { .. } | MetadataError::WrittenByNewer { .. }) => {
            ServerPersistenceHealth::MetadataUnsupported
        }
        Err(_) => ServerPersistenceHealth::MetadataCorrupt,
    }
}

fn duplicate_server_roots(app: &App, id: ServerId) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let directory = app.paths().persistent_servers_dir();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return roots;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if ephervex_storage::metadata::read_server_metadata(&path)
            .is_ok_and(|record| record.id == id)
        {
            roots.push(path);
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

/// Which retained capture a snapshot reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureScope {
    Retained,
    LatestRun,
}

/// The newest `limit` lines of the latest run a capture directory holds,
/// whichever host wrote it.
pub(crate) fn read_latest_run_capture(
    directory: &Path,
    limit: usize,
) -> CoreResult<CaptureSnapshot> {
    read_capture_snapshot(directory, limit, CaptureScope::LatestRun)
}

fn read_capture_snapshot(
    directory: &Path,
    limit: usize,
    scope: CaptureScope,
) -> CoreResult<CaptureSnapshot> {
    let files = capture_segment_paths(directory)?;
    snapshot_from_segments(directory, files, limit, scope)
}

/// The capture segments in a capture directory, in no particular order. A
/// directory that does not exist yet has none.
pub(crate) fn capture_segment_paths(directory: &Path) -> CoreResult<Vec<PathBuf>> {
    let mut files = Vec::new();
    if directory.is_dir() {
        for entry in
            std::fs::read_dir(directory).map_err(|source| ephervex_server::ServerError::Io {
                path: directory.to_path_buf(),
                source,
            })?
        {
            let path = entry
                .map_err(|source| ephervex_server::ServerError::Io {
                    path: directory.to_path_buf(),
                    source,
                })?
                .path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("capture-"))
                && path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("jsonl"))
            {
                files.push(path);
            }
        }
    }
    Ok(files)
}

/// What retention has removed from a capture directory, or nothing when no
/// report is readable.
pub(crate) fn read_capture_retention(directory: &Path) -> CaptureRetention {
    std::fs::read(directory.join(ephervex_server::CAPTURE_INDEX_FILE))
        .ok()
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default()
}

/// Reads the newest `limit` lines from listed capture segments. Retention
/// removes the oldest segments while the supervisor runs, so a listed segment
/// can be gone by the time it is read.
fn snapshot_from_segments(
    directory: &Path,
    mut files: Vec<PathBuf>,
    limit: usize,
    scope: CaptureScope,
) -> CoreResult<CaptureSnapshot> {
    files.sort();
    // Retention removes the oldest segments first, so a run whose first
    // segment is still here lost nothing, whatever earlier runs lost.
    let mut latest_run_is_whole = false;
    if scope == CaptureScope::LatestRun
        && let Some(start) = files.iter().rposition(|path| {
            !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(ephervex_server::segment_continues_run)
        })
    {
        files.drain(..start);
        latest_run_is_whole = true;
    }
    let mut pruned_while_reading = false;
    let mut lines = Vec::with_capacity(limit.min(2_000));
    'segments: for path in files.into_iter().rev() {
        if lines.len() == limit {
            break;
        }
        let body = match std::fs::read(&path) {
            Ok(body) => body,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                pruned_while_reading = true;
                continue;
            }
            Err(source) => {
                return Err(ephervex_server::ServerError::Io { path, source }.into());
            }
        };
        for line in body
            .rsplit(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            if let Ok(captured) = serde_json::from_slice::<CapturedLine>(line) {
                lines.push(captured);
                if lines.len() == limit {
                    break 'segments;
                }
            }
        }
    }
    lines.reverse();
    // The run lost a segment after it was listed whole.
    latest_run_is_whole &= !pruned_while_reading;
    let retention = if latest_run_is_whole {
        CaptureRetention::default()
    } else {
        read_capture_retention(directory)
    };
    Ok(CaptureSnapshot {
        lines,
        health: CaptureHealth::Available,
        retention,
        pruned_while_reading,
    })
}

fn storage_io(path: &Path, source: std::io::Error) -> CoreError {
    RegistryError::Io {
        path: path.to_path_buf(),
        source,
    }
    .into()
}

// Runtime classification has no "unreadable evidence" payload because a
// frontend should only act on the conservative result. This synthetic value is
// never persisted and makes that unknown-running result displayable.
fn synthetic_unverifiable_evidence() -> ephervex_server::ProcessEvidence {
    ephervex_server::ProcessEvidence {
        role: ephervex_server::ProcessRole::Supervisor,
        pid: 0,
        boot_id: String::new(),
        start_ticks: 0,
        executable: PathBuf::new(),
        executable_device: None,
        executable_inode: None,
        started_at: Utc::now(),
    }
}

/// A server staging root and the claim that proves it has a live owner. A
/// launcher killed mid-creation leaves the root with its claim unlocked, and
/// the next server creation collects it.
struct StagingCleanup {
    path: PathBuf,
    armed: std::cell::Cell<bool>,
    owner: std::cell::RefCell<Option<ScratchOwner>>,
}

struct InstallationCleanup {
    game_dir: PathBuf,
    source_dir: Option<PathBuf>,
    armed: std::cell::Cell<bool>,
}

impl InstallationCleanup {
    fn new(game_dir: PathBuf, source_dir: Option<PathBuf>) -> Self {
        Self {
            game_dir,
            source_dir,
            armed: std::cell::Cell::new(true),
        }
    }

    fn disarm(&self) {
        self.armed.set(false);
    }
}

impl Drop for InstallationCleanup {
    fn drop(&mut self) {
        if self.armed.get() {
            let _ = std::fs::remove_dir_all(&self.game_dir);
            if let Some(source_dir) = &self.source_dir {
                let _ = std::fs::remove_dir_all(source_dir);
            }
        }
    }
}

impl StagingCleanup {
    /// Claims `path` before it exists, and collects the staging roots of
    /// launchers that are gone from the directory beside it.
    fn claim(path: PathBuf) -> std::io::Result<Self> {
        let owner = ScratchOwner::claim(&path)?;
        if let Some(parent) = path.parent() {
            sweep_abandoned(parent, |name| {
                name.starts_with('.') && name.contains(".staging-")
            });
        }
        Ok(Self {
            path,
            armed: std::cell::Cell::new(true),
            owner: std::cell::RefCell::new(Some(owner)),
        })
    }

    /// The staging root now belongs to the finished server.
    fn disarm(&self) {
        self.armed.set(false);
        if let Some(owner) = self.owner.borrow_mut().take() {
            owner.release();
        }
    }
}

impl Drop for StagingCleanup {
    fn drop(&mut self) {
        if self.armed.get() {
            let removed = match std::fs::remove_dir_all(&self.path) {
                Ok(()) => true,
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            };
            if removed && let Some(owner) = self.owner.get_mut().take() {
                owner.release();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use ephervex_model::LoaderSelection;
    use ephervex_storage::Paths;
    use fastnbt::Value;

    use super::*;

    fn server_archive(path: &Path, entries: &[&str]) {
        use std::io::Write as _;

        let mut writer = zip::ZipWriter::new(std::fs::File::create(path).expect("create"));
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for name in entries {
            writer.start_file(*name, options).expect("start entry");
            writer.write_all(b"x").expect("write entry");
        }
        writer.finish().expect("finish");
    }

    #[test]
    fn a_server_archive_with_an_entry_name_extraction_refuses_is_refused_up_front() {
        let directory = tempfile::tempdir().expect("temp dir");
        let archive = directory.path().join("server.zip");
        server_archive(&archive, &["mods/one.jar", "docs\\readme.txt"]);

        let error = validate_server_archive(&archive, "1.21.1", &neoforge("21.1.77"))
            .expect_err("unsafe entry name");

        assert!(matches!(
            error,
            CoreError::Pack(ephervex_pack::PackError::EntryPathUnsafe { .. })
        ));
    }

    #[test]
    fn a_well_formed_server_archive_passes_validation() {
        let directory = tempfile::tempdir().expect("temp dir");
        let archive = directory.path().join("server.zip");
        server_archive(&archive, &["server/mods/one.jar", "server/config/a.toml"]);

        validate_server_archive(&archive, "1.21.1", &neoforge("21.1.77")).expect("valid");
    }

    fn neoforge(version: &str) -> LoaderSelection {
        LoaderSelection::exact(ephervex_model::LoaderKind::NeoForge, version)
    }

    fn archive_conflict(
        entries: &[&str],
        minecraft: &str,
        loader: &LoaderSelection,
    ) -> Option<crate::server_pack::ServerArchiveConflict> {
        let directory = tempfile::tempdir().expect("temp dir");
        let archive = directory.path().join("server.zip");
        server_archive(&archive, entries);
        match validate_server_archive(&archive, minecraft, loader) {
            Ok(()) => None,
            Err(CoreError::ServerArchiveDisagrees { conflict, .. }) => Some(conflict),
            Err(other) => panic!("unexpected refusal: {other:?}"),
        }
    }

    #[test]
    fn a_vanilla_selection_is_refused_for_server_files_that_carry_mods() {
        use crate::server_pack::ServerArchiveConflict;

        assert_eq!(
            archive_conflict(&["mods/one.jar"], "26.1.2", &LoaderSelection::vanilla()),
            Some(ServerArchiveConflict::ModsNeedLoader {
                selected: ephervex_model::LoaderKind::Vanilla
            })
        );
        assert_eq!(
            archive_conflict(&["world/level.dat"], "26.1.2", &LoaderSelection::vanilla()),
            None,
            "server files with no mods can still make a vanilla server"
        );
    }

    #[test]
    fn a_selection_the_archives_loader_contradicts_is_refused() {
        use crate::server_pack::ServerArchiveConflict;
        use ephervex_model::LoaderKind;

        let shipped = &[
            "ServerFiles/mods/one.jar",
            "ServerFiles/neoforge-21.1.77-installer.jar",
        ];
        assert_eq!(
            archive_conflict(shipped, "1.21.1", &neoforge("21.1.77")),
            None
        );
        assert_eq!(
            archive_conflict(shipped, "1.21.1", &LoaderSelection::vanilla()),
            Some(ServerArchiveConflict::Loader {
                archive: LoaderKind::NeoForge,
                selected: LoaderKind::Vanilla,
            })
        );
        assert_eq!(
            archive_conflict(
                shipped,
                "1.21.1",
                &LoaderSelection::exact(LoaderKind::Forge, "47.2.0")
            ),
            Some(ServerArchiveConflict::Loader {
                archive: LoaderKind::NeoForge,
                selected: LoaderKind::Forge,
            })
        );
        assert_eq!(
            archive_conflict(shipped, "1.21.1", &neoforge("21.1.80")),
            Some(ServerArchiveConflict::LoaderVersion {
                archive: "21.1.77".to_owned(),
                selected: "21.1.80".to_owned(),
            })
        );
        assert_eq!(
            archive_conflict(shipped, "1.21", &neoforge("21.1.77")),
            Some(ServerArchiveConflict::MinecraftVersion {
                archive: "1.21.1".to_owned(),
                selected: "1.21".to_owned(),
            })
        );

        let forge = &["libraries/net/minecraftforge/forge/1.20.1-47.2.0/forge.jar"];
        assert_eq!(
            archive_conflict(
                forge,
                "1.20.2",
                &LoaderSelection::exact(LoaderKind::Forge, "47.2.0")
            ),
            Some(ServerArchiveConflict::MinecraftVersion {
                archive: "1.20.1".to_owned(),
                selected: "1.20.2".to_owned(),
            })
        );
    }

    #[tokio::test]
    async fn a_server_the_archive_contradicts_is_refused_before_a_root_is_made() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let archive = directory.path().join("ServerFiles-4.2.zip");
        server_archive(
            &archive,
            &[
                "ServerFiles-4.2/mods/one.jar",
                "ServerFiles-4.2/neoforge-26.1.2.94-installer.jar",
            ],
        );
        let options = ServerCreateOptions {
            content: ServerContentSource::Archive {
                path: archive.clone(),
            },
            ..ServerCreateOptions::default()
        };

        let error = app
            .create_server(
                NewServer::new("26.1.2 Server", "26.1.2", LoaderSelection::vanilla()),
                &options,
                &CancellationToken::new(),
            )
            .await
            .expect_err("a vanilla server cannot load the archive's mods");

        assert!(
            matches!(error, CoreError::ServerArchiveDisagrees { .. }),
            "{error:?}"
        );
        assert_eq!(error.message_id(), "error-server-archive-loader-differs");
        assert!(app.list_servers().expect("list").is_empty());
        for class in [
            ephervex_model::StorageClass::Persistent,
            ephervex_model::StorageClass::Temporary,
        ] {
            let root = app.paths().servers_dir(class);
            let leftovers = std::fs::read_dir(&root).map_or(0, Iterator::count);
            assert_eq!(leftovers, 0, "{}", root.display());
        }
    }

    #[test]
    fn a_properties_file_java_cannot_load_is_refused_and_left_untouched() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join(SERVER_PROPERTIES_FILE);
        std::fs::write(&path, b"motd=ok\nlevel-name=bad\\u12G4\n").expect("seed");

        let merge = merge_network_file(&path, &ServerNetworkSettings::default());
        assert!(matches!(
            merge,
            Err(CoreError::Server(
                ephervex_server::ServerError::MalformedPropertiesEscape { line: 2, .. }
            ))
        ));
        assert!(matches!(
            read_properties(&path),
            Err(CoreError::Server(
                ephervex_server::ServerError::MalformedPropertiesEscape { line: 2, .. }
            ))
        ));
        let error = read_properties(&path).expect_err("malformed escape");
        assert_eq!(error.failing_path().as_deref(), Some(path.as_path()));
        assert_eq!(
            std::fs::read(&path).expect("read"),
            b"motd=ok\nlevel-name=bad\\u12G4\n"
        );
    }

    #[tokio::test]
    async fn server_observers_receive_one_terminal_result_for_the_complete_run() {
        for code in [0, 7] {
            let root = tempfile::tempdir().expect("root");
            let (observer, mut events) = ServerObserver::channel();
            let prepared = PreparedServerStart {
                history: None,
                command: ephervex_server::ServerCommand {
                    java: PathBuf::from("/bin/sh"),
                    arguments: vec!["-c".to_owned(), format!("exit {code}")],
                    working_directory: root.path().join("server"),
                },
                root: root.path().to_path_buf(),
                capture: root.path().join("capture"),
                operation: OperationReporter::silent("test-server-run").id(),
                claim: None,
            };
            let exit = App::run_prepared_server(prepared, &observer, Hosting::Attached)
                .await
                .expect("run");
            assert_eq!(exit.code, Some(code));
            let events: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
            assert!(
                matches!(events.last(), Some(ephervex_server::ServerEvent::Finished { exit: Some(exit) }) if exit.code == Some(code))
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|event| matches!(event, ephervex_server::ServerEvent::Finished { .. }))
                    .count(),
                1
            );
        }
    }

    #[test]
    fn downloads_made_while_preparing_a_start_reach_the_observer_under_the_start_operation() {
        let (observer, mut events) = ServerObserver::channel();
        let reporter = OperationReporter::new(
            "operation-starting-server",
            true,
            std::sync::Arc::new(ServerDownloadProgress { observer }),
        );

        reporter.begin_stage("operation-stage-preparing-environment".to_owned());

        let Ok(ephervex_server::ServerEvent::Downloading(snapshot)) = events.try_recv() else {
            panic!("the download was not reported through the observer");
        };
        assert_eq!(snapshot.id, reporter.id());
        assert_eq!(
            snapshot.stage.as_deref(),
            Some("operation-stage-preparing-environment")
        );
    }

    #[tokio::test]
    async fn a_start_reports_its_operation_as_running_with_a_stage_before_any_download() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let mut server = app
            .registry_for_services()
            .create_server(NewServer::new("test", "1.20.1", LoaderSelection::vanilla()))
            .expect("scaffold");
        server.installation = ServerInstallation::Installed {
            launch: ServerLaunch::Jar {
                path: ServerRelativePath::new("server.jar").expect("relative"),
            },
        };
        app.registry_for_services()
            .update_server(&mut server)
            .expect("update");
        let (observer, mut events) = ServerObserver::channel();

        app.prepare_server_start(server.id, None, &observer, &CancellationToken::new())
            .await
            .err()
            .expect("consent is required, so the start stops before Java planning");

        let events: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        let Some(ephervex_server::ServerEvent::Preparing { operation }) = events.first() else {
            panic!("the start did not announce itself first: {events:?}");
        };
        let Some(ephervex_server::ServerEvent::Downloading(snapshot)) = events.get(1) else {
            panic!("the operation was never begun: {events:?}");
        };
        assert_eq!(snapshot.id, *operation);
        assert_eq!(snapshot.status, ephervex_model::OperationStatus::Running);
        assert_eq!(
            snapshot.stage.as_deref(),
            Some("operation-stage-preparing-environment")
        );
    }

    fn stand_in_prepared(root: &Path, script: &str) -> PreparedServerStart {
        PreparedServerStart {
            history: None,
            command: ephervex_server::ServerCommand {
                java: PathBuf::from("/bin/sh"),
                arguments: vec!["-c".to_owned(), script.to_owned()],
                working_directory: root.join("server"),
            },
            root: root.to_path_buf(),
            capture: root.join("capture"),
            operation: OperationReporter::silent("test-server-cancel").id(),
            claim: None,
        }
    }

    #[tokio::test]
    async fn a_server_run_records_that_it_started_and_how_it_stopped() {
        let base = tempfile::tempdir().expect("base");
        let root = tempfile::tempdir().expect("root");
        let paths = ephervex_storage::Paths::rooted_at(base.path());
        let id = ServerId::new();
        let mut prepared = stand_in_prepared(root.path(), "echo 'Done (1s)!'; exit 3");
        prepared.history = Some(ServerHistory {
            paths: paths.clone(),
            id,
            address: "localhost:25565".to_owned(),
        });
        let (observer, mut events) = ServerObserver::channel();

        let _ = App::run_prepared_server(prepared, &observer, Hosting::Attached).await;

        let recorded =
            ephervex_storage::read_host_events(&paths, ephervex_storage::EventHost::Server(id));
        assert_eq!(
            recorded.iter().map(|event| event.kind).collect::<Vec<_>>(),
            [
                ephervex_storage::HostEventKind::ServerStarted,
                ephervex_storage::HostEventKind::ServerStopped
            ]
        );
        assert_eq!(recorded[0].subject, "localhost:25565");
        assert_eq!(recorded[1].subject, "3");
        // The run's own events still reach whoever watches it, in order, and
        // end with the finish.
        let mut last = None;
        while let Ok(event) = events.try_recv() {
            last = Some(event);
        }
        assert!(matches!(
            last,
            Some(ephervex_server::ServerEvent::Finished { exit: Some(_) })
        ));
    }

    #[tokio::test]
    async fn a_server_that_never_started_has_no_start_in_its_history() {
        let base = tempfile::tempdir().expect("base");
        let root = tempfile::tempdir().expect("root");
        let paths = ephervex_storage::Paths::rooted_at(base.path());
        let id = ServerId::new();
        let mut prepared = stand_in_prepared(root.path(), "exit 0");
        prepared.command.java = PathBuf::from("/nonexistent/java");
        prepared.history = Some(ServerHistory {
            paths: paths.clone(),
            id,
            address: "localhost:25565".to_owned(),
        });
        let (observer, _events) = ServerObserver::channel();

        let result = App::run_prepared_server(prepared, &observer, Hosting::Attached).await;

        assert!(result.is_err());
        assert!(
            ephervex_storage::read_host_events(&paths, ephervex_storage::EventHost::Server(id))
                .is_empty()
        );
    }

    #[tokio::test]
    async fn canceling_a_preparation_that_has_not_finished_starts_nothing() {
        let (observer, mut events) = ServerObserver::channel();
        let cancel = CancellationToken::new();
        cancel.cancel();

        let result = App::unless_canceled(std::future::pending(), &observer, &cancel).await;

        let error = result.err().expect("canceled");
        assert!(error.is_cancellation(), "{error}");
        assert!(matches!(
            events.try_recv(),
            Ok(ephervex_server::ServerEvent::Finished { exit: None })
        ));
    }

    #[tokio::test]
    async fn canceling_a_running_server_start_stops_it_gracefully_and_reports_a_requested_stop() {
        let root = tempfile::tempdir().expect("root");
        let (observer, mut events) = ServerObserver::channel();
        let cancel = CancellationToken::new();
        let prepared = stand_in_prepared(
            root.path(),
            "echo 'Done (1s)!'; while read -r line; do [ \"$line\" = stop ] && exit 0; done",
        );
        let run = tokio::spawn({
            let cancel = cancel.clone();
            async move {
                App::supervise_until_canceled(
                    ServerId::new(),
                    prepared,
                    &observer,
                    &cancel,
                    Hosting::Attached,
                )
                .await
            }
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while let Some(event) = events.recv().await {
                if matches!(event, ephervex_server::ServerEvent::Started { .. }) {
                    break;
                }
            }
        })
        .await
        .expect("started");

        cancel.cancel();
        let exit = tokio::time::timeout(std::time::Duration::from_secs(20), run)
            .await
            .expect("the stop was answered without waiting for the control timeout")
            .expect("join")
            .expect("exit");

        assert!(exit.stop_requested);
        assert_eq!(exit.code, Some(0));
    }

    #[tokio::test]
    async fn a_server_start_that_ends_on_its_own_reports_its_own_exit() {
        let root = tempfile::tempdir().expect("root");
        let (observer, _events) = ServerObserver::channel();
        let prepared = stand_in_prepared(root.path(), "exit 3");

        let exit = App::supervise_until_canceled(
            ServerId::new(),
            prepared,
            &observer,
            &CancellationToken::new(),
            Hosting::Attached,
        )
        .await
        .expect("exit");

        assert_eq!(exit.code, Some(3));
        assert!(!exit.stop_requested);
        assert!(!exit.finished_starting);
    }

    #[tokio::test]
    async fn restarting_a_server_emits_no_terminal_result_until_the_replacement_stops() {
        let root = tempfile::tempdir().expect("root");
        let server_root = root.path().to_path_buf();
        let (observer, mut events) = ServerObserver::channel();
        let prepared = PreparedServerStart {
            history: None,
            command: ephervex_server::ServerCommand {
                java: PathBuf::from("/bin/sh"),
                arguments: vec![
                    "-c".to_owned(),
                    "while read -r line; do [ \"$line\" = stop ] && exit 0; done".to_owned(),
                ],
                working_directory: root.path().join("server"),
            },
            root: server_root.clone(),
            capture: root.path().join("capture"),
            operation: OperationReporter::silent("test-server-restart").id(),
            claim: None,
        };
        let run = tokio::spawn(async move {
            App::run_prepared_server(prepared, &observer, Hosting::Attached).await
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while let Some(event) = events.recv().await {
                if matches!(event, ephervex_server::ServerEvent::Started { .. }) {
                    break;
                }
            }
        })
        .await
        .expect("started");
        assert!(matches!(
            send_control(&server_root, &ControlAction::Restart)
                .await
                .expect("restart"),
            ControlResponse::Restarted { .. }
        ));
        let before_stop: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert!(
            !before_stop
                .iter()
                .any(|event| matches!(event, ephervex_server::ServerEvent::Finished { .. }))
        );
        assert!(matches!(
            send_control(&server_root, &ControlAction::Stop)
                .await
                .expect("stop"),
            ControlResponse::Exited(_)
        ));
        run.await.expect("join").expect("run");
        let after_stop: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert_eq!(
            after_stop
                .iter()
                .filter(|event| matches!(event, ephervex_server::ServerEvent::Finished { .. }))
                .count(),
            1
        );
    }

    fn claimed_by_another_operation(
        app: &App,
        server: &ServerRecord,
    ) -> ephervex_storage::HostClaim {
        app.registry_for_services()
            .claim_host(ephervex_storage::RecordRef::Server(server.id))
            .expect("claim")
    }

    #[test]
    fn changes_to_a_server_are_refused_while_another_operation_holds_its_claim() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let _start = claimed_by_another_operation(&app, &server);

        let settings = app
            .set_server_runtime_settings(server.id, None, None)
            .expect_err("settings");
        let property = app
            .set_server_property(server.id, "motd", "changed")
            .expect_err("property");
        let deletion = app
            .delete_server(server.id, FileDisposition::Remove)
            .expect_err("deletion");

        for error in [settings, property, deletion] {
            assert_eq!(error.message_id(), "error-registry-host-busy", "{error}");
        }
        assert!(server.root.is_dir(), "the refused deletion removed nothing");
    }

    /// A server whose directory was copied from another server, so its root
    /// holds that server's metadata.
    fn copy_foreign_metadata_into(server: &ServerRecord) -> Vec<u8> {
        let mut foreign = server.clone();
        foreign.id = ServerId::new();
        ephervex_storage::metadata::write_server_metadata(&server.root, &foreign)
            .expect("foreign write");
        std::fs::read(ephervex_storage::metadata::server_metadata_path(
            &server.root,
        ))
        .expect("read")
    }

    #[test]
    fn changes_to_a_server_whose_root_holds_another_servers_metadata_name_that_root() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let metadata_before = copy_foreign_metadata_into(&server);

        let settings = app
            .set_server_runtime_settings(server.id, None, None)
            .expect_err("settings");
        let property = app
            .set_server_property(server.id, "motd", "changed")
            .expect_err("property");
        let deletion = app
            .delete_server(server.id, FileDisposition::Remove)
            .expect_err("deleting the files of an unverifiable directory");

        for error in [settings, property, deletion] {
            assert_eq!(
                error.message_id(),
                "error-registry-server-metadata-foreign",
                "{error}"
            );
            assert_eq!(error.failing_path().as_deref(), Some(server.root.as_path()));
        }
        assert!(server.root.is_dir(), "the refused deletion removed nothing");
        assert_eq!(
            std::fs::read(ephervex_storage::metadata::server_metadata_path(
                &server.root
            ))
            .expect("read"),
            metadata_before
        );
        assert!(app.server(server.id).is_ok(), "the record is kept");
    }

    #[test]
    fn a_server_whose_root_holds_another_servers_metadata_is_forgotten_with_its_files_kept() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let metadata_before = copy_foreign_metadata_into(&server);

        app.delete_server(server.id, FileDisposition::Keep)
            .expect("forgetting the record needs no readable metadata");

        assert!(app.server(server.id).is_err());
        assert_eq!(
            std::fs::read(ephervex_storage::metadata::server_metadata_path(
                &server.root
            ))
            .expect("read"),
            metadata_before,
            "the directory is left as it was"
        );
    }

    #[test]
    fn deleting_a_client_names_the_linked_server_root_that_holds_another_servers_metadata() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let (_, server) = linked_server_in_client_with_entry(&app);
        let client_id = server.linked_client_id.expect("linked");
        let client = app.client(client_id).expect("client");
        copy_foreign_metadata_into(&server);

        let error = app
            .delete_client(client_id, FileDisposition::Remove)
            .expect_err("the server's files cannot be verified");

        assert_eq!(
            error.message_id(),
            "error-registry-server-metadata-foreign",
            "{error}"
        );
        assert_eq!(error.failing_path().as_deref(), Some(server.root.as_path()));
        assert!(client.root.is_dir() && server.root.is_dir());
        assert!(app.client(client_id).is_ok() && app.server(server.id).is_ok());
    }

    #[test]
    fn deleting_a_client_whose_root_holds_another_instances_metadata_names_that_root() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let client = app
            .registry_for_services()
            .create_client(ephervex_storage::NewClient::new(
                "Copied Client",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("client");
        app.registry_for_services()
            .publish_client(&client)
            .expect("publish");
        let mut foreign = client.clone();
        foreign.id = ephervex_model::InstanceId::new();
        ephervex_storage::metadata::write_client_metadata(&client.root, &foreign)
            .expect("foreign write");

        let error = app
            .delete_client(client.id, FileDisposition::Remove)
            .expect_err("the files cannot be verified");

        assert_eq!(
            error.message_id(),
            "error-registry-instance-metadata-foreign",
            "{error}"
        );
        assert_eq!(error.failing_path().as_deref(), Some(client.root.as_path()));
        assert!(client.root.is_dir());

        app.delete_client(client.id, FileDisposition::Keep)
            .expect("the record is forgotten");
        assert!(app.client(client.id).is_err());
        assert!(client.root.is_dir(), "the files are kept");
    }

    #[tokio::test]
    async fn a_refused_client_deletion_leaves_its_linked_servers_untouched() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let (_, server) = linked_server_in_client_with_entry(&app);
        let client_id = server.linked_client_id.expect("linked");
        let client = app.client(client_id).expect("client");
        let mut foreign = client.clone();
        foreign.id = ephervex_model::InstanceId::new();
        ephervex_storage::metadata::write_client_metadata(&client.root, &foreign)
            .expect("foreign write");

        let plain = app
            .delete_client(client_id, FileDisposition::Remove)
            .expect_err("plain deletion");
        let stopping = app
            .delete_client_stopping_linked_servers(client_id, FileDisposition::Remove)
            .await
            .expect_err("deletion that stops servers");

        for error in [plain, stopping] {
            assert_eq!(
                error.message_id(),
                "error-registry-instance-metadata-foreign",
                "{error}"
            );
        }
        assert!(client.root.is_dir() && server.root.is_dir());
        assert!(app.client(client_id).is_ok() && app.server(server.id).is_ok());
    }

    #[test]
    fn a_client_is_forgotten_with_a_linked_server_whose_root_holds_another_servers_metadata() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let (_, server) = linked_server_in_client_with_entry(&app);
        let client_id = server.linked_client_id.expect("linked");
        let client = app.client(client_id).expect("client");
        copy_foreign_metadata_into(&server);

        let deleted = app
            .delete_client(client_id, FileDisposition::Keep)
            .expect("both records are forgotten");

        assert_eq!(deleted.len(), 1);
        assert!(app.client(client_id).is_err() && app.server(server.id).is_err());
        assert!(
            client.root.is_dir() && server.root.is_dir(),
            "files are kept"
        );
    }

    #[tokio::test]
    async fn a_server_start_is_refused_while_another_operation_holds_its_claim() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let _deletion = claimed_by_another_operation(&app, &server);

        let error = app
            .start_server(server.id, None, &ServerObserver::silent())
            .await
            .expect_err("a server being changed is not started");

        assert_eq!(error.message_id(), "error-registry-host-busy", "{error}");
    }

    #[tokio::test]
    async fn a_prepared_start_keeps_its_claim_until_the_supervisor_owns_the_runtime_lock() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        std::fs::create_dir_all(server.root.join("server")).expect("server directory");
        let mut prepared = stand_in_prepared(
            &server.root,
            "while read -r line; do [ \"$line\" = stop ] && exit 0; done",
        );
        prepared.claim = Some(claimed_by_another_operation(&app, &server));
        assert!(
            app.registry_for_services()
                .claim_host(ephervex_storage::RecordRef::Server(server.id))
                .is_err(),
            "the prepared start holds the server"
        );
        let (observer, mut events) = ServerObserver::channel();
        let run = tokio::spawn(async move {
            App::run_prepared_server(prepared, &observer, Hosting::Attached).await
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while let Some(event) = events.recv().await {
                if matches!(event, ephervex_server::ServerEvent::Started { .. }) {
                    break;
                }
            }
        })
        .await
        .expect("started");

        drop(
            app.registry_for_services()
                .claim_host(ephervex_storage::RecordRef::Server(server.id))
                .expect("the runtime lock keeps changes out now, not the claim"),
        );
        let error = app
            .set_server_runtime_settings(server.id, None, None)
            .expect_err("a running server is not changed");
        assert_eq!(
            error.message_id(),
            "error-server-already-running",
            "{error}"
        );

        send_control(&server.root, &ControlAction::Stop)
            .await
            .expect("stop");
        run.await.expect("join").expect("run");
    }

    #[tokio::test]
    async fn a_server_preparation_failure_finishes_its_observer() {
        let root = tempfile::tempdir().expect("root");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(root.path())).expect("app");
        let (observer, mut events) = ServerObserver::channel();
        assert!(
            app.start_server(ServerId::new(), None, &observer)
                .await
                .is_err()
        );
        let events: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert!(matches!(
            events.last(),
            Some(ephervex_server::ServerEvent::Finished { exit: None })
        ));
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, ephervex_server::ServerEvent::Finished { .. }))
                .count(),
            1
        );
    }

    fn test_app(base: &Path) -> App {
        App::open_at(Paths::rooted_at(base)).expect("open app")
    }

    fn remember_active_account(app: &mut App, id: &str, name: &str, kind: AccountKind) {
        app.mutate_config(|config| {
            config.remember_account(id, name, kind, "2026-01-01T00:00:00Z");
            assert!(config.set_active_account(id));
        })
        .expect("config");
    }

    #[test]
    fn automatic_port_prefers_start_and_advances_past_unavailable_candidates() {
        let selected = select_available_port_with(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            25_565,
            8,
            |port| port == 25_565,
            |address| {
                if address.port() == 25_566 {
                    Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, "busy"))
                } else {
                    Ok(())
                }
            },
        )
        .expect("candidate");
        assert_eq!(selected, 25_567);

        let preferred = select_available_port_with(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            25_565,
            1,
            |_| false,
            |_| Ok(()),
        )
        .expect("preferred");
        assert_eq!(preferred, 25_565);
    }

    #[test]
    fn automatic_port_search_is_bounded_without_wrapping() {
        let attempts = std::cell::Cell::new(0usize);
        let error = select_available_port_with(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            u16::MAX - 1,
            100,
            |_| false,
            |_| {
                attempts.set(attempts.get() + 1);
                Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, "busy"))
            },
        )
        .expect_err("bounded exhaustion");
        assert!(matches!(error, CoreError::Server(_)));
        assert_eq!(attempts.get(), 2);
    }

    #[test]
    fn automatic_port_uses_a_real_loopback_bind_check() {
        let occupied = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind fixture");
        let port = occupied.local_addr().expect("address").port();
        if port > u16::MAX - 100 {
            return;
        }
        let selected = select_available_port_with(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            port,
            100,
            |_| false,
            |address| TcpListener::bind(address).map(drop),
        )
        .expect("next port");
        assert!(selected > port);
    }

    #[test]
    fn microsoft_account_uses_its_authenticated_uuid_for_online_mode() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        let microsoft_id = Uuid::new_v4();
        remember_active_account(
            &mut app,
            &microsoft_id.to_string(),
            "OnlineDeveloper",
            AccountKind::Microsoft,
        );
        let profile = app
            .default_operator_profile(&ServerNetworkSettings {
                online_mode: true,
                ..ServerNetworkSettings::default()
            })
            .expect("authenticated profile");

        assert_eq!(profile.id, microsoft_id);
        assert_eq!(profile.identity, ServerOperatorIdentity::Online);
    }

    #[test]
    fn microsoft_account_uses_its_name_derived_uuid_for_offline_mode() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        let microsoft_id = Uuid::new_v4();
        remember_active_account(
            &mut app,
            &microsoft_id.to_string(),
            "OnlineDeveloper",
            AccountKind::Microsoft,
        );
        let profile = app
            .default_operator_profile(&ServerNetworkSettings::default())
            .expect("offline identity");

        assert_eq!(profile.id, ephervex_auth::offline_uuid("OnlineDeveloper"));
        assert_ne!(profile.id, microsoft_id);
        assert_eq!(profile.identity, ServerOperatorIdentity::Offline);
    }

    #[test]
    fn offline_account_resolves_only_for_offline_mode() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        let offline_id = ephervex_auth::offline_uuid("Developer");
        remember_active_account(
            &mut app,
            &offline_id.to_string(),
            "Developer",
            AccountKind::Offline,
        );
        assert!(
            app.default_operator_profile(&ServerNetworkSettings {
                online_mode: true,
                ..ServerNetworkSettings::default()
            })
            .is_none()
        );
        let profile = app
            .default_operator_profile(&ServerNetworkSettings::default())
            .expect("offline profile");
        assert_eq!(profile.id, offline_id);
        assert_eq!(profile.identity, ServerOperatorIdentity::Offline);
    }

    #[test]
    fn malformed_or_missing_online_uuid_is_never_derived_from_the_name() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        let online = ServerNetworkSettings {
            online_mode: true,
            ..ServerNetworkSettings::default()
        };
        assert!(app.default_operator_profile(&online).is_none());

        remember_active_account(&mut app, "not-a-uuid", "Unsafe", AccountKind::Microsoft);
        assert!(app.default_operator_profile(&online).is_none());
    }

    #[test]
    fn a_server_request_can_choose_online_or_offline_accounts_with_either_port_choice() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        assert!(!app.config().server_defaults.online_mode);

        let mut automatic = NewServer::new("A", "1.20.1", LoaderSelection::vanilla());
        app.resolve_creation_network(&mut automatic)
            .expect("resolve");
        assert!(!automatic.network.online_mode, "the configured default");

        let mut automatic =
            NewServer::new("A", "1.20.1", LoaderSelection::vanilla()).with_online_mode(true);
        app.resolve_creation_network(&mut automatic)
            .expect("resolve");
        assert!(automatic.network.online_mode, "the chosen mode");

        let mut explicit =
            NewServer::new("B", "1.20.1", LoaderSelection::vanilla()).with_online_mode(true);
        explicit.port_selection = ServerPortSelection::Explicit(25570);
        app.resolve_creation_network(&mut explicit)
            .expect("resolve");
        assert!(explicit.network.online_mode);
        assert_eq!(explicit.network.port, 25570);
    }

    #[test]
    fn a_chosen_port_keeps_the_configured_network_access() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        app.mutate_config(|config| config.server_defaults.network_access = NetworkAccess::Lan)
            .expect("configure LAN access");

        let mut request =
            NewServer::new("A", "1.20.1", LoaderSelection::vanilla()).with_port(25570);
        app.resolve_creation_network(&mut request).expect("resolve");
        assert_eq!(request.network.port, 25570);
        assert_eq!(request.network.access, NetworkAccess::Lan);
    }

    #[test]
    fn default_server_configuration_resolves_a_microsoft_account_for_operator_setup() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        let microsoft_id = Uuid::new_v4();
        remember_active_account(
            &mut app,
            &microsoft_id.to_string(),
            "DefaultDeveloper",
            AccountKind::Microsoft,
        );
        assert!(!app.config().server_defaults.online_mode);
        assert!(app.config().server_defaults.make_default_account_operator);

        let setup = app
            .default_operator_setup(&ServerNetworkSettings::default())
            .expect("enabled default intent");
        let profile = setup.profile.expect("usable default profile");
        assert_eq!(profile.id, ephervex_auth::offline_uuid("DefaultDeveloper"));
        assert_eq!(profile.identity, ServerOperatorIdentity::Offline);
    }

    fn scaffold_server(app: &App) -> ServerRecord {
        app.registry_for_services()
            .create_server(NewServer::new(
                "stats",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold")
    }

    #[test]
    fn tick_rate_commands_follow_the_loader_and_version_that_provide_them() {
        use ephervex_model::LoaderKind::{Forge, NeoForge, Vanilla};

        assert_eq!(tick_rate_command(Forge, "1.20.1"), Some("forge tps"));
        assert_eq!(tick_rate_command(Forge, "1.12.2"), Some("forge tps"));
        assert_eq!(tick_rate_command(NeoForge, "1.20.1"), Some("forge tps"));
        assert_eq!(tick_rate_command(NeoForge, "1.20.2"), Some("neoforge tps"));
        assert_eq!(tick_rate_command(NeoForge, "1.21.1"), Some("neoforge tps"));
        assert_eq!(tick_rate_command(Vanilla, "1.20.2"), None);
        assert_eq!(tick_rate_command(Vanilla, "1.20.3"), Some("tick query"));
        assert_eq!(tick_rate_command(Vanilla, "1.21.4"), Some("tick query"));
    }

    #[test]
    fn a_version_this_build_cannot_rank_gets_no_vanilla_tick_command() {
        assert_eq!(
            tick_rate_command(ephervex_model::LoaderKind::Vanilla, "not-a-version"),
            None
        );
    }

    #[test]
    fn statistics_are_read_from_the_latest_run_only() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let record = scaffold_server(&app);
        let capture = app.paths().server_capture_dir(record.id);
        std::fs::create_dir_all(&capture).expect("capture dir");
        let line = |text: &str| {
            let captured = CapturedLine {
                timestamp: Utc::now(),
                stream: ephervex_server::CaptureStream::Stdout,
                text: text.to_owned(),
                truncated: false,
                omitted_bytes: 0,
            };
            format!("{}\n", serde_json::to_string(&captured).expect("serialize"))
        };
        std::fs::write(
            capture.join("capture-0001.jsonl"),
            line("[12:00:00] [Server thread/INFO]: There are 3 of a max of 20 players online: A, B, C"),
        )
        .expect("first run");
        std::fs::write(
            capture.join("capture-0002.jsonl"),
            line("[12:10:00] [Server thread/INFO]: There are 1 of a max of 20 players online: D"),
        )
        .expect("second run");

        let statistics = app.server_statistics(record.id).expect("statistics");

        let roster = statistics.players().expect("roster");
        assert_eq!(roster.names, ["D"]);
        assert_eq!(roster.online, 1);
    }

    #[test]
    fn a_server_that_never_ran_has_no_statistics() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let record = scaffold_server(&app);

        let statistics = app.server_statistics(record.id).expect("statistics");

        assert!(statistics.players().is_none());
        assert!(statistics.tick_rates().is_empty());
    }

    #[test]
    fn operators_are_listed_from_ops_json_and_the_file_is_left_alone() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let record = scaffold_server(&app);
        let game = ephervex_storage::metadata::server_game_dir(&record.root);
        std::fs::create_dir_all(&game).expect("game dir");
        assert!(
            app.server_operators(record.id)
                .expect("absent file")
                .operators
                .is_empty()
        );

        let text = r#"[{"uuid":"11111111-1111-4111-8111-111111111111","name":"Alice","level":4}]"#;
        std::fs::write(game.join(OPERATORS_FILE), text).expect("ops");

        let listing = app.server_operators(record.id).expect("listing");

        assert_eq!(listing.operators.len(), 1);
        assert_eq!(listing.operators[0].name, "Alice");
        assert_eq!(listing.operators[0].level, Some(4));
        assert_eq!(
            std::fs::read_to_string(game.join(OPERATORS_FILE)).expect("ops"),
            text
        );
    }

    #[test]
    fn an_unreadable_or_oversized_operator_list_is_refused() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let record = scaffold_server(&app);
        let game = ephervex_storage::metadata::server_game_dir(&record.root);
        std::fs::create_dir_all(&game).expect("game dir");

        std::fs::write(game.join(OPERATORS_FILE), "not json").expect("ops");
        assert!(app.server_operators(record.id).is_err());

        let padding = " ".repeat(usize::try_from(OPERATORS_FILE_LIMIT_BYTES).expect("limit"));
        std::fs::write(game.join(OPERATORS_FILE), format!("[]{padding}")).expect("ops");
        assert!(app.server_operators(record.id).is_err());
    }

    #[test]
    fn operator_setup_preserves_existing_entries_and_server_property_semantics() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        let microsoft_id = Uuid::new_v4();
        remember_active_account(
            &mut app,
            &microsoft_id.to_string(),
            "OnlineDeveloper",
            AccountKind::Microsoft,
        );
        let network = ServerNetworkSettings::default();
        let profile = app
            .default_operator_profile(&network)
            .expect("offline identity from Microsoft account");
        let unrelated = Uuid::new_v4();
        let selected = profile.id;
        assert_ne!(selected, microsoft_id);
        std::fs::write(
            directory.path().join(OPERATORS_FILE),
            format!(
                r#"[{{"uuid":"{unrelated}","name":"Existing","level":2,"bypassesPlayerLimit":true,"extension":"keep"}}]"#
            ),
        )
        .expect("fixture");
        let properties = directory.path().join(SERVER_PROPERTIES_FILE);
        std::fs::write(&properties, "op-permission-level=2\nmotd=keep\n")
            .expect("properties fixture");
        materialize_operator_setup(
            directory.path(),
            &network,
            Some(&ServerOperatorSetup {
                permission_level: ephervex_model::OperatorPermissionLevel::from_value(4)
                    .expect("level"),
                profile: Some(profile),
            }),
        )
        .expect("materialize");
        merge_network_file(&properties, &network).expect("network merge");

        let operators = OperatorsDocument::parse(
            &std::fs::read_to_string(directory.path().join(OPERATORS_FILE)).expect("ops"),
        )
        .expect("parse");
        assert_eq!(operators.entries().count(), 2);
        assert!(operators.entries().any(|entry| entry.uuid == unrelated));
        assert!(operators.entries().any(|entry| {
            entry.uuid == selected && entry.level() == Some(4) && entry.name == "OnlineDeveloper"
        }));
        let operator_json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(directory.path().join(OPERATORS_FILE)).expect("ops"),
        )
        .expect("JSON");
        assert_eq!(operator_json[0]["extension"], "keep");
        let properties = std::fs::read_to_string(properties).expect("properties");
        assert!(properties.contains("op-permission-level=2"));
        assert!(properties.contains("motd=keep"));
    }

    #[test]
    fn operator_setup_keeps_entries_minecraft_accepts_with_missing_or_zero_levels() {
        let directory = tempfile::tempdir().expect("temp dir");
        let zero = Uuid::new_v4();
        let no_level = Uuid::new_v4();
        let no_bypass = Uuid::new_v4();
        let selected = Uuid::new_v4();
        std::fs::write(
            directory.path().join(OPERATORS_FILE),
            format!(
                r#"[{{"uuid":"{zero}","name":"Zero","level":0,"bypassesPlayerLimit":false}},{{"uuid":"{no_level}","name":"NoLevel","bypassesPlayerLimit":true}},{{"uuid":"{no_bypass}","name":"NoBypass","level":3}}]"#
            ),
        )
        .expect("fixture");

        materialize_operator_setup(
            directory.path(),
            &ServerNetworkSettings::default(),
            Some(&ServerOperatorSetup {
                permission_level: ephervex_model::OperatorPermissionLevel::default(),
                profile: Some(ServerOperatorProfile {
                    id: selected,
                    name: "Developer".to_owned(),
                    identity: ServerOperatorIdentity::Offline,
                }),
            }),
        )
        .expect("tolerant entries must not block the start");

        let operators: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(directory.path().join(OPERATORS_FILE)).expect("ops"),
        )
        .expect("JSON");
        assert_eq!(operators[0]["level"], 0);
        assert!(operators[1].get("level").is_none());
        assert_eq!(operators[1]["bypassesPlayerLimit"], true);
        assert_eq!(operators[2]["level"], 3);
        assert!(operators[2].get("bypassesPlayerLimit").is_none());
        assert_eq!(operators[3]["uuid"], selected.to_string());
        assert_eq!(operators[3]["level"], 4);
    }

    #[test]
    fn operator_setup_keeps_elements_minecraft_skips_and_still_adds_the_operator() {
        let directory = tempfile::tempdir().expect("temp dir");
        let selected = Uuid::new_v4();
        std::fs::write(
            directory.path().join(OPERATORS_FILE),
            r#"[{"name":"NoUuid"},{"uuid":"not-a-uuid","name":"BadUuid"},{"uuid":"44444444-4444-4444-8444-444444444444"}]"#,
        )
        .expect("fixture");

        materialize_operator_setup(
            directory.path(),
            &ServerNetworkSettings::default(),
            Some(&ServerOperatorSetup {
                permission_level: ephervex_model::OperatorPermissionLevel::default(),
                profile: Some(ServerOperatorProfile {
                    id: selected,
                    name: "Developer".to_owned(),
                    identity: ServerOperatorIdentity::Offline,
                }),
            }),
        )
        .expect("elements Minecraft skips must not block the start");

        let operators: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(directory.path().join(OPERATORS_FILE)).expect("ops"),
        )
        .expect("JSON");
        assert_eq!(operators[0], serde_json::json!({"name": "NoUuid"}));
        assert_eq!(
            operators[1],
            serde_json::json!({"uuid": "not-a-uuid", "name": "BadUuid"})
        );
        assert_eq!(operators[3]["uuid"], selected.to_string());
        assert_eq!(operators[3]["level"], 4);
    }

    #[test]
    fn operator_setup_waits_when_the_profile_does_not_match_the_authentication_mode() {
        let directory = tempfile::tempdir().expect("temp dir");
        let setup = ServerOperatorSetup {
            permission_level: ephervex_model::OperatorPermissionLevel::default(),
            profile: Some(ServerOperatorProfile {
                id: Uuid::new_v4(),
                name: "OnlineDeveloper".to_owned(),
                identity: ServerOperatorIdentity::Online,
            }),
        };

        materialize_operator_setup(
            directory.path(),
            &ServerNetworkSettings::default(),
            Some(&setup),
        )
        .expect("incompatible intent remains pending");

        assert!(!directory.path().join(OPERATORS_FILE).exists());
    }

    #[tokio::test]
    async fn start_without_global_consent_never_writes_eula_true() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let mut server = app
            .registry_for_services()
            .create_server(NewServer::new("test", "1.20.1", LoaderSelection::vanilla()))
            .expect("scaffold");
        server.installation = ServerInstallation::Installed {
            launch: ServerLaunch::Jar {
                path: ServerRelativePath::new("server.jar").expect("relative"),
            },
        };
        app.registry_for_services()
            .update_server(&mut server)
            .expect("update");

        let error = app
            .start_server(server.id, None, &ServerObserver::silent())
            .await
            .expect_err("consent required before Java planning or spawn");
        assert!(matches!(
            error,
            CoreError::Server(ephervex_server::ServerError::EulaNotAccepted)
        ));
        assert!(!server.root.join("server/eula.txt").exists());
    }

    #[test]
    fn accepting_and_revoking_eula_is_global_and_durable() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        assert_eq!(app.server_eula_status(), EulaStatus::NotAccepted);
        assert!(matches!(
            app.accept_server_eula().expect("accept"),
            EulaStatus::Accepted { .. }
        ));
        assert!(matches!(
            test_app(directory.path()).server_eula_status(),
            EulaStatus::Accepted { .. }
        ));
        app.revoke_server_eula().expect("revoke");
        assert_eq!(app.server_eula_status(), EulaStatus::NotAccepted);
    }

    #[tokio::test]
    async fn a_server_name_a_rename_would_refuse_is_refused_before_a_root_is_made() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let too_long = "n".repeat(crate::instance::MAX_ENTITY_NAME_CHARS + 1);

        for name in ["", "two\nlines", too_long.as_str()] {
            let error = app
                .create_server(
                    NewServer::new(name, "1.20.1", LoaderSelection::vanilla()),
                    &ServerCreateOptions::default(),
                    &CancellationToken::new(),
                )
                .await
                .expect_err("the name is refused");
            assert!(
                matches!(error, CoreError::EntityNameInvalid { .. }),
                "{name:?}: {error:?}"
            );
        }

        assert!(app.list_servers().expect("list").is_empty());
        for class in [
            ephervex_model::StorageClass::Persistent,
            ephervex_model::StorageClass::Temporary,
        ] {
            let root = app.paths().servers_dir(class);
            let leftovers = std::fs::read_dir(&root).map_or(0, Iterator::count);
            assert_eq!(leftovers, 0, "{}", root.display());
        }
    }

    #[tokio::test]
    async fn installation_refuses_to_merge_into_an_occupied_target() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "occupied",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        std::fs::write(server.root.join("server/unknown.txt"), "unknown").expect("seed");

        let error = app
            .install_server(
                server.id,
                &ServerCreateOptions::default(),
                &CancellationToken::new(),
            )
            .await
            .expect_err("occupied target must fail before network access");
        assert!(matches!(
            error,
            CoreError::Storage(ephervex_storage::StorageError::Registry(
                RegistryError::RootOccupied { .. }
            ))
        ));
    }

    #[test]
    fn runtime_settings_are_written_to_metadata_before_the_index_copy() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "runtime settings",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let java_override = JavaOverride::new("/opt/jdk/bin/java");
        let jvm_override = JvmSettings {
            min_memory_mib: Some(768),
            max_memory_mib: Some(2048),
            jvm_args: vec!["-Dexample=true".to_owned()],
        };

        let committed = app
            .set_server_runtime_settings(
                server.id,
                Some(java_override.clone()),
                Some(jvm_override.clone()),
            )
            .expect("update runtime settings");
        assert_eq!(committed.record.java_override, Some(java_override.clone()));
        assert_eq!(committed.record.jvm_override, Some(jvm_override.clone()));

        let canonical = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        assert_eq!(canonical.java_override, Some(java_override.clone()));
        assert_eq!(canonical.jvm_override, Some(jvm_override.clone()));
        let indexed = app.server(server.id).expect("indexed recovery copy");
        assert_eq!(indexed.java_override, Some(java_override));
        assert_eq!(indexed.jvm_override, Some(jvm_override));
    }

    #[test]
    fn a_server_setting_change_keeps_a_committed_rename_the_index_row_lags_behind() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "indexed",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let mut renamed = server.clone();
        renamed.name = "renamed".to_owned();
        ephervex_storage::metadata::write_server_metadata(&server.root, &renamed)
            .expect("canonical write");
        assert_eq!(app.server(server.id).expect("row").name, "indexed");

        let committed = app
            .set_server_runtime_settings(
                server.id,
                Some(JavaOverride::new("/opt/jdk/bin/java")),
                None,
            )
            .expect("update runtime settings");

        assert_eq!(committed.record.name, "renamed");
        let canonical = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        assert_eq!(canonical.name, "renamed");
        assert_eq!(app.server(server.id).expect("row").name, "renamed");
    }

    #[test]
    fn a_server_setting_change_reaches_the_persistent_root_its_promotion_moved_it_to() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "promoted",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let moved = app
            .paths()
            .server_root(ephervex_model::StorageClass::Persistent, server.id);
        std::fs::create_dir_all(moved.parent().expect("parent")).expect("parent directory");
        std::fs::rename(&server.root, &moved).expect("the promotion's rename");
        let mut promoted = server.clone();
        promoted.root.clone_from(&moved);
        promoted.storage = ephervex_model::StorageClass::Persistent;
        promoted.updated_at = Utc::now();
        ephervex_storage::metadata::write_server_metadata(&moved, &promoted)
            .expect("the promotion's metadata");
        assert_eq!(
            app.registry_for_services()
                .indexed_server(server.id)
                .expect("row")
                .root,
            server.root,
            "the promotion never reached the index"
        );

        let committed = app
            .set_server_runtime_settings(
                server.id,
                Some(JavaOverride::new("/opt/jdk/bin/java")),
                None,
            )
            .expect("the change follows the moved files");

        assert_eq!(committed.record.root, moved);
        let canonical =
            ephervex_storage::metadata::read_server_metadata(&moved).expect("canonical metadata");
        assert_eq!(
            canonical.java_override,
            Some(JavaOverride::new("/opt/jdk/bin/java"))
        );
        let row = app
            .registry_for_services()
            .indexed_server(server.id)
            .expect("row");
        assert_eq!(row.root, moved);
        assert_eq!(row.storage, ephervex_model::StorageClass::Persistent);
    }

    #[test]
    fn a_server_setting_change_keeps_an_edit_made_while_its_root_was_missing() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let mut server = app
            .registry_for_services()
            .create_server(
                NewServer::new("before", "1.20.1", LoaderSelection::vanilla())
                    .with_storage(ephervex_model::StorageClass::Persistent),
            )
            .expect("scaffold");
        let away = server.root.with_extension("away");
        std::fs::rename(&server.root, &away).expect("unmount");
        server.name = "renamed".to_owned();
        app.registry_for_services()
            .update_server(&mut server)
            .expect("index-only edit");
        std::fs::rename(&away, &server.root).expect("remount");

        let committed = app
            .set_server_runtime_settings(
                server.id,
                Some(JavaOverride::new("/opt/jdk/bin/java")),
                None,
            )
            .expect("update runtime settings");

        assert_eq!(committed.record.name, "renamed");
        let canonical = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        assert_eq!(canonical.name, "renamed");
        assert!(
            !canonical
                .attention
                .contains(&ephervex_model::AttentionReason::MissingRoot)
        );
    }

    #[test]
    fn a_servers_jvm_settings_change_without_touching_its_java_pin() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new("jvm", "1.20.1", LoaderSelection::vanilla()))
            .expect("scaffold");
        let java = app
            .set_server_java_override(server.id, Some(JavaOverride::new("/opt/jdk-21/bin/java")))
            .expect("pin Java")
            .record
            .java_override;

        let jvm = JvmSettings {
            min_memory_mib: Some(1024),
            max_memory_mib: Some(4096),
            jvm_args: vec!["-Dkept=1".to_owned()],
        };
        let committed = app
            .set_server_jvm_settings(server.id, Some(jvm.clone()))
            .expect("save JVM settings");
        assert_eq!(committed.record.jvm_override, Some(jvm));
        assert_eq!(committed.record.java_override, java);

        let cleared = app
            .set_server_jvm_settings(server.id, None)
            .expect("follow the global settings");
        assert_eq!(cleared.record.jvm_override, None);
        assert_eq!(cleared.record.java_override, java);
    }

    #[test]
    fn a_relative_server_java_override_is_stored_as_an_absolute_path() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "relative java",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");

        let committed = app
            .set_server_runtime_settings(server.id, Some(JavaOverride::new("jdk/bin/java")), None)
            .expect("update runtime settings");

        let stored = committed
            .record
            .java_override
            .expect("override is stored")
            .path;
        assert!(stored.is_absolute(), "{stored:?}");
        assert!(stored.ends_with("jdk/bin/java"), "{stored:?}");
        let canonical = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        assert_eq!(canonical.java_override, Some(JavaOverride::new(stored)));
    }

    #[cfg(unix)]
    #[test]
    fn a_server_java_override_that_is_not_utf8_is_refused_and_not_saved() {
        use std::os::unix::ffi::OsStrExt as _;

        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "non-utf8 java",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let bad = directory.path().join(std::ffi::OsStr::from_bytes(b"j\xff"));

        let error = app
            .set_server_runtime_settings(server.id, Some(JavaOverride::new(&bad)), None)
            .expect_err("a Java path with no text form is refused");

        assert_eq!(error.message_id(), "error-paths-not-utf8");
        assert_eq!(error.failing_path(), Some(bad));
        assert!(
            app.server(server.id)
                .expect("server")
                .java_override
                .is_none()
        );
        let canonical = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        assert!(canonical.java_override.is_none());
    }

    #[test]
    fn server_runtime_settings_whose_layered_heap_range_is_invalid_are_refused() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "invalid heap",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");

        // The default global range is 512..4096 MiB.
        let error = app
            .set_server_runtime_settings(
                server.id,
                None,
                Some(JvmSettings {
                    max_memory_mib: Some(256),
                    ..JvmSettings::default()
                }),
            )
            .expect_err("a maximum below the global minimum cannot launch");

        assert!(
            matches!(
                error,
                CoreError::JavaSettingsInvalid {
                    minimum_mib: 512,
                    maximum_mib: 256,
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(
            app.server(server.id)
                .expect("server")
                .jvm_override
                .is_none()
        );
    }

    #[test]
    fn partial_network_change_keeps_unspecified_settings() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "partial network",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        app.set_server_network(
            server.id,
            ServerNetworkSettings {
                online_mode: true,
                access: NetworkAccess::Lan,
                port: 25_570,
                bind_address: None,
            },
        )
        .expect("initial network");

        let committed = app
            .update_server_network(
                server.id,
                &ServerNetworkChange {
                    port: Some(25_571),
                    ..ServerNetworkChange::default()
                },
            )
            .expect("port-only change");
        assert_eq!(
            committed.record.network,
            ServerNetworkSettings {
                online_mode: true,
                access: NetworkAccess::Lan,
                port: 25_571,
                bind_address: None,
            }
        );
        let properties = std::fs::read_to_string(server_properties_path(&committed.record))
            .expect("properties file");
        assert!(properties.contains("online-mode=true"));
        assert!(properties.contains("server-port=25571"));

        let committed = app
            .update_server_network(
                server.id,
                &ServerNetworkChange {
                    online_mode: Some(false),
                    ..ServerNetworkChange::default()
                },
            )
            .expect("online mode off");
        assert!(!committed.record.network.online_mode);
        assert_eq!(committed.record.network.access, NetworkAccess::Lan);
        assert_eq!(committed.record.network.port, 25_571);
    }

    #[test]
    fn a_refused_property_leaves_the_network_settings_and_file_of_a_grouped_save_unchanged() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "grouped save",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let stored = app
            .set_server_properties(
                server.id,
                ServerNetworkSettings {
                    online_mode: true,
                    access: NetworkAccess::Lan,
                    port: 25_570,
                    bind_address: None,
                },
                &[("motd".to_owned(), "before".to_owned())],
            )
            .expect("initial save");
        let path = server_properties_path(&stored.record);
        let before = std::fs::read_to_string(&path).expect("properties file");

        let error = app
            .set_server_properties(
                server.id,
                ServerNetworkSettings {
                    online_mode: false,
                    access: NetworkAccess::Localhost,
                    port: 25_599,
                    bind_address: None,
                },
                &[
                    ("motd".to_owned(), "after".to_owned()),
                    ("server-port".to_owned(), "1".to_owned()),
                ],
            )
            .expect_err("a protected key is refused");

        assert!(matches!(
            error,
            CoreError::Server(ephervex_server::ServerError::ProtectedProperty { .. })
        ));
        assert_eq!(std::fs::read_to_string(&path).expect("file"), before);
        assert_eq!(
            app.server(server.id).expect("record").network,
            stored.record.network
        );
    }

    /// Makes the canonical metadata directory read-only so a registry commit
    /// fails while the game directory stays writable. Returns `None` when the
    /// process can write there regardless (for example as root).
    #[cfg(unix)]
    fn block_metadata_commits(root: &Path) -> Option<MetadataWriteBlock> {
        use std::os::unix::fs::PermissionsExt;

        let directory = ephervex_storage::metadata::server_metadata_path(root)
            .parent()
            .expect("metadata directory")
            .to_path_buf();
        let original = std::fs::metadata(&directory)
            .expect("metadata dir")
            .permissions();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o555))
            .expect("make read-only");
        let block = MetadataWriteBlock {
            directory: directory.clone(),
            original,
        };
        let probe = directory.join("probe");
        if std::fs::write(&probe, b"").is_ok() {
            let _ = std::fs::remove_file(&probe);
            return None;
        }
        Some(block)
    }

    #[cfg(unix)]
    struct MetadataWriteBlock {
        directory: PathBuf,
        original: std::fs::Permissions,
    }

    #[cfg(unix)]
    impl Drop for MetadataWriteBlock {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.directory, self.original.clone());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_commit_restores_server_properties_after_a_grouped_save() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "failed grouped commit",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let stored = app
            .set_server_properties(
                server.id,
                ServerNetworkSettings {
                    online_mode: true,
                    access: NetworkAccess::Lan,
                    port: 25_570,
                    bind_address: None,
                },
                &[("motd".to_owned(), "before".to_owned())],
            )
            .expect("initial save");
        let path = server_properties_path(&stored.record);
        let before = std::fs::read(&path).expect("properties file");

        let Some(_block) = block_metadata_commits(&stored.record.root) else {
            return;
        };
        let error = app
            .set_server_properties(
                server.id,
                ServerNetworkSettings {
                    online_mode: false,
                    access: NetworkAccess::Localhost,
                    port: 25_599,
                    bind_address: None,
                },
                &[("motd".to_owned(), "after".to_owned())],
            )
            .expect_err("the registry commit fails");

        assert!(matches!(error, CoreError::Storage(_)), "{error:?}");
        assert_eq!(std::fs::read(&path).expect("file"), before);
        assert_eq!(
            app.server(server.id).expect("record").network,
            stored.record.network
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_commit_restores_server_properties_after_a_network_change() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "failed network commit",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let stored = app
            .update_server_network(
                server.id,
                &ServerNetworkChange {
                    port: Some(25_570),
                    ..ServerNetworkChange::default()
                },
            )
            .expect("initial change");
        let path = server_properties_path(&stored.record);
        let before = std::fs::read(&path).expect("properties file");

        let Some(_block) = block_metadata_commits(&stored.record.root) else {
            return;
        };
        let error = app
            .update_server_network(
                server.id,
                &ServerNetworkChange {
                    port: Some(25_571),
                    online_mode: Some(false),
                    ..ServerNetworkChange::default()
                },
            )
            .expect_err("the registry commit fails");

        assert!(matches!(error, CoreError::Storage(_)), "{error:?}");
        assert_eq!(std::fs::read(&path).expect("file"), before);
        assert_eq!(
            app.server(server.id).expect("record").network,
            stored.record.network
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_metadata_directory_sync_failure_keeps_server_properties_and_the_index_in_step() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "unsynced network commit",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let metadata_directory = ephervex_storage::metadata::server_metadata_path(&server.root)
            .parent()
            .expect("metadata directory")
            .to_path_buf();
        std::fs::set_permissions(&metadata_directory, std::fs::Permissions::from_mode(0o300))
            .expect("restrict metadata directory");
        let unsyncable = std::fs::File::open(&metadata_directory).is_err();
        let result = unsyncable.then(|| {
            app.update_server_network(
                server.id,
                &ServerNetworkChange {
                    port: Some(25_571),
                    ..ServerNetworkChange::default()
                },
            )
        });
        std::fs::set_permissions(&metadata_directory, std::fs::Permissions::from_mode(0o700))
            .expect("restore metadata directory");
        let Some(result) = result else {
            return;
        };

        let committed = result.expect("published metadata is a committed save");
        assert!(matches!(
            committed.warnings.as_slice(),
            [ephervex_storage::ServerCommitWarning::MetadataNotDurable { .. }]
        ));
        assert_eq!(
            ephervex_storage::metadata::read_server_metadata(&server.root)
                .expect("canonical metadata")
                .network
                .port,
            25_571
        );
        assert_eq!(app.server(server.id).expect("index").network.port, 25_571);
        let properties =
            std::fs::read_to_string(server_properties_path(&server)).expect("properties file");
        assert!(properties.contains("server-port=25571"), "{properties}");
    }

    #[test]
    fn every_server_commit_warning_has_a_localized_message_carrying_its_detail() {
        for warning in [
            ServerCommitWarning::IndexOutOfSync {
                detail: "disk I/O error".to_owned(),
            },
            ServerCommitWarning::MetadataNotDurable {
                detail: "input/output error".to_owned(),
            },
        ] {
            let message = server_commit_warning_message(&warning);

            let (ServerCommitWarning::IndexOutOfSync { detail }
            | ServerCommitWarning::MetadataNotDurable { detail }) = &warning;
            assert!(message.contains(detail.as_str()), "`{message}`");
            assert!(message.starts_with("The change was saved"), "`{message}`");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn using_automatic_java_on_a_server_whose_metadata_directory_cannot_sync_commits_and_warns()
     {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "unsynced java fix",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let metadata_directory = ephervex_storage::metadata::server_metadata_path(&server.root)
            .parent()
            .expect("metadata directory")
            .to_path_buf();
        std::fs::set_permissions(&metadata_directory, std::fs::Permissions::from_mode(0o300))
            .expect("restrict metadata directory");
        let unsyncable = std::fs::File::open(&metadata_directory).is_err();
        let result = if unsyncable {
            Some(
                app.apply_fix(
                    crate::InstalledHost::Server(server.id),
                    &crate::DiagnosticFix::UseAutomaticJava,
                    &OperationReporter::silent("fixing"),
                    &CancellationToken::new(),
                )
                .await,
            )
        } else {
            None
        };
        std::fs::set_permissions(&metadata_directory, std::fs::Permissions::from_mode(0o700))
            .expect("restore metadata directory");
        let Some(result) = result else {
            return;
        };

        let outcome = result.expect("published metadata is a committed fix");
        assert!(outcome.is_complete());
        assert!(matches!(
            outcome.server_warnings.as_slice(),
            [ServerCommitWarning::MetadataNotDurable { .. }]
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_commit_removes_a_server_properties_file_the_save_created() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "failed first save",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let path = server_properties_path(&server);
        let _ = std::fs::remove_file(&path);

        let Some(_block) = block_metadata_commits(&server.root) else {
            return;
        };
        app.update_server_network(
            server.id,
            &ServerNetworkChange {
                port: Some(25_571),
                ..ServerNetworkChange::default()
            },
        )
        .expect_err("the registry commit fails");

        assert!(!path.exists());
    }

    #[test]
    fn a_grouped_server_save_writes_the_network_and_every_property_once() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "grouped write",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");

        let committed = app
            .set_server_properties(
                server.id,
                ServerNetworkSettings {
                    online_mode: false,
                    access: NetworkAccess::Lan,
                    port: 25_580,
                    bind_address: None,
                },
                &[
                    ("motd".to_owned(), "hello".to_owned()),
                    ("max-players".to_owned(), "7".to_owned()),
                ],
            )
            .expect("grouped save");

        assert_eq!(committed.record.network.port, 25_580);
        let properties = std::fs::read_to_string(server_properties_path(&committed.record))
            .expect("properties file");
        assert!(properties.contains("server-port=25580"));
        assert!(properties.contains("motd=hello"));
        assert!(properties.contains("max-players=7"));
    }

    #[test]
    fn partial_network_change_resolves_the_custom_bind_address() {
        let custom = ServerNetworkSettings {
            online_mode: true,
            access: NetworkAccess::Custom,
            port: 25_565,
            bind_address: Some("192.168.1.5".to_owned()),
        };

        let port_only = ServerNetworkChange {
            port: Some(25_600),
            ..ServerNetworkChange::default()
        };
        assert_eq!(
            port_only.applied_to(&custom).expect("port").bind_address,
            custom.bind_address
        );

        let leave_custom = ServerNetworkChange {
            access: Some(NetworkAccess::Localhost),
            ..ServerNetworkChange::default()
        };
        assert_eq!(
            leave_custom
                .applied_to(&custom)
                .expect("localhost")
                .bind_address,
            None
        );

        let address_without_custom = ServerNetworkChange {
            bind_address: Some("10.0.0.1".to_owned()),
            ..ServerNetworkChange::default()
        };
        assert!(
            address_without_custom
                .applied_to(&ServerNetworkSettings::default())
                .is_err()
        );

        let custom_without_address = ServerNetworkChange {
            access: Some(NetworkAccess::Custom),
            ..ServerNetworkChange::default()
        };
        let applied = custom_without_address
            .applied_to(&ServerNetworkSettings::default())
            .expect("applies");
        assert!(network_properties(&applied).is_err());
    }

    #[test]
    fn network_advisories_report_exposure_and_a_busy_port() {
        let port = 25_565;
        let (observer, mut events) = ServerObserver::channel();
        let network = ServerNetworkSettings {
            online_mode: false,
            access: NetworkAccess::Custom,
            port,
            bind_address: Some(Ipv4Addr::LOCALHOST.to_string()),
        };

        emit_network_advisories_with(&network, &observer, |address| {
            assert_eq!(address, SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
            Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "reserved by another process",
            ))
        })
        .expect("advisory checks");
        assert!(matches!(
            events.try_recv().expect("exposure warning"),
            ephervex_server::ServerEvent::Warning(ServerWarning::OfflineModeExposed)
        ));
        assert!(matches!(
            events.try_recv().expect("port warning"),
            ephervex_server::ServerEvent::Warning(ServerWarning::PortUnavailable { port: warned, .. })
                if warned == port
        ));
    }

    #[test]
    fn capture_snapshot_reads_newest_records_without_reordering_them() {
        let directory = tempfile::tempdir().expect("temp dir");
        let captured = |text: &str| CapturedLine {
            timestamp: Utc::now(),
            stream: ephervex_server::CaptureStream::Stdout,
            text: text.to_owned(),
            truncated: false,
            omitted_bytes: 0,
        };
        let segment = |name: &str, lines: &[CapturedLine]| {
            let mut body = Vec::new();
            for line in lines {
                serde_json::to_writer(&mut body, line).expect("serialize capture");
                body.push(b'\n');
            }
            std::fs::write(directory.path().join(name), body).expect("write capture segment");
        };
        segment(
            "capture-20260813T120000-old.jsonl",
            &[captured("old one"), captured("old two")],
        );
        segment(
            "capture-20260813T130000-new.jsonl",
            &[
                captured("new one"),
                captured("new two"),
                captured("new three"),
            ],
        );

        let snapshot =
            read_capture_snapshot(directory.path(), 2, CaptureScope::Retained).expect("snapshot");
        assert_eq!(
            snapshot
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["new two", "new three"]
        );
        assert!(
            read_capture_snapshot(directory.path(), 0, CaptureScope::Retained)
                .expect("metadata-only snapshot")
                .lines
                .is_empty()
        );
    }

    fn write_capture_segment(directory: &Path, name: &str, texts: &[&str]) {
        let mut body = Vec::new();
        for text in texts {
            let line = CapturedLine {
                timestamp: Utc::now(),
                stream: ephervex_server::CaptureStream::Stdout,
                text: (*text).to_owned(),
                truncated: false,
                omitted_bytes: 0,
            };
            serde_json::to_writer(&mut body, &line).expect("serialize capture");
            body.push(b'\n');
        }
        std::fs::write(directory.join(name), body).expect("write capture segment");
    }

    #[tokio::test]
    async fn a_server_that_stopped_on_a_class_version_error_is_explained_from_its_capture() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        crate::test_fixtures::seed_minecraft(app.paths().cache_dir()).await;
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "class version",
                "1.21.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        let failed = ephervex_server::ServerExit {
            code: Some(1),
            signal: None,
            finished_starting: false,
            stop_requested: false,
        };
        let capture = app.paths().server_capture_dir(server.id);
        std::fs::create_dir_all(&capture).expect("capture directory");
        write_capture_segment(
            &capture,
            "capture-20260813T120000.000Z-a.jsonl",
            &["Starting net.minecraft.server.Main"],
        );
        assert_eq!(
            app.server_java_failure(server.id, &failed, None)
                .await
                .expect("read"),
            None,
            "a run without the error explains nothing"
        );

        write_capture_segment(
            &capture,
            "capture-20260813T130000.000Z-b.jsonl",
            &[
                "Error: LinkageError occurred while loading main class net.minecraft.server.Main",
                "\tjava.lang.UnsupportedClassVersionError: net/minecraft/server/Main has been \
                 compiled by a more recent version of the Java Runtime (class file version \
                 65.0), this version of the Java Runtime only recognizes class file versions \
                 up to 61.0",
            ],
        );
        let java_17 = crate::test_fixtures::fake_java(&directory.path().join("jdk-17"), "17.0.12");
        let failure = app
            .server_java_failure(server.id, &failed, Some(&java_17))
            .await
            .expect("read")
            .expect("the latest run's failure");
        assert_eq!(failure.mismatch.class_major, 21);
        assert_eq!(failure.mismatch.runtime_major, Some(17));
        assert_eq!(failure.expected.major(), 21);
        assert_eq!(
            failure.attempted.map(|runtime| runtime.path),
            Some(java_17),
            "the runtime the run was started with"
        );

        let java_21 = crate::test_fixtures::fake_java(&directory.path().join("jdk-21"), "21.0.8");
        let failure = app
            .server_java_failure(server.id, &failed, Some(&java_21))
            .await
            .expect("read")
            .expect("the latest run's failure");
        assert_eq!(
            failure.attempted, None,
            "a runtime that could not have printed the error is not named"
        );

        let stopped = ephervex_server::ServerExit {
            stop_requested: true,
            ..failed
        };
        assert_eq!(
            app.server_java_failure(server.id, &stopped, None)
                .await
                .expect("read"),
            None,
            "a server stopped on request did not fail"
        );
    }

    #[tokio::test]
    async fn a_server_failure_without_the_jvm_message_reads_no_runtime() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        crate::test_fixtures::seed_minecraft(app.paths().cache_dir()).await;
        let server = app
            .registry_for_services()
            .create_server(NewServer::new(
                "no java failure",
                "1.21.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold");
        // A pinned runtime that leaves a mark whenever it is run.
        let probed = directory.path().join("probed");
        let java = directory.path().join("marking-java");
        std::fs::write(
            &java,
            format!("#!/bin/sh\ntouch '{}'\nexit 1\n", probed.display()),
        )
        .expect("write java");
        std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755))
            .expect("make java executable");
        app.set_server_runtime_settings(server.id, Some(JavaOverride::new(&java)), None)
            .expect("pin");
        let capture = app.paths().server_capture_dir(server.id);
        std::fs::create_dir_all(&capture).expect("capture directory");
        write_capture_segment(
            &capture,
            "capture-20260813T120000.000Z-a.jsonl",
            &[
                "Exception in server tick loop",
                "java.lang.OutOfMemoryError: Java heap space",
            ],
        );
        let failed = ephervex_server::ServerExit {
            code: Some(1),
            signal: None,
            finished_starting: true,
            stop_requested: false,
        };

        assert_eq!(
            app.server_java_failure(server.id, &failed, None)
                .await
                .expect("read"),
            None
        );
        assert!(
            !probed.exists(),
            "no runtime was run to explain a non-Java failure"
        );
    }

    fn texts(snapshot: &CaptureSnapshot) -> Vec<&str> {
        snapshot
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect()
    }

    #[test]
    fn the_latest_run_snapshot_leaves_out_earlier_runs_and_spans_its_own_rotated_segments() {
        let directory = tempfile::tempdir().expect("temp dir");
        write_capture_segment(
            directory.path(),
            "capture-20260813T120000.000Z-a.jsonl",
            &["old one", "old two"],
        );
        write_capture_segment(
            directory.path(),
            "capture-20260813T130000.000Z-b.jsonl",
            &["new one", "new two"],
        );
        write_capture_segment(
            directory.path(),
            "capture-20260813T130500.000Z-c.continued.jsonl",
            &["new three"],
        );

        let latest = read_capture_snapshot(directory.path(), 100, CaptureScope::LatestRun)
            .expect("snapshot");
        assert_eq!(texts(&latest), ["new one", "new two", "new three"]);
        let retained =
            read_capture_snapshot(directory.path(), 100, CaptureScope::Retained).expect("snapshot");
        assert_eq!(
            texts(&retained),
            ["old one", "old two", "new one", "new two", "new three"]
        );
    }

    #[test]
    fn a_run_that_has_written_nothing_yet_has_an_empty_latest_run_snapshot() {
        let directory = tempfile::tempdir().expect("temp dir");
        write_capture_segment(
            directory.path(),
            "capture-20260813T120000.000Z-a.jsonl",
            &["old one"],
        );
        write_capture_segment(
            directory.path(),
            "capture-20260813T130000.000Z-b.jsonl",
            &[],
        );

        let latest = read_capture_snapshot(directory.path(), 100, CaptureScope::LatestRun)
            .expect("snapshot");
        assert!(latest.lines.is_empty());
    }

    #[test]
    fn a_latest_run_that_lost_no_segment_reports_no_pruned_output_from_earlier_runs() {
        let directory = tempfile::tempdir().expect("temp dir");
        write_capture_segment(
            directory.path(),
            "capture-20260813T120000.000Z-a.jsonl",
            &["only run"],
        );
        let retention = ephervex_server::CaptureRetention {
            removed_segments: 3,
            removed_bytes: 10,
            removed_lines: 9,
            earliest_retained_at: None,
        };
        std::fs::write(
            directory.path().join(ephervex_server::CAPTURE_INDEX_FILE),
            serde_json::to_vec(&retention).expect("index"),
        )
        .expect("write index");

        let latest = read_capture_snapshot(directory.path(), 100, CaptureScope::LatestRun)
            .expect("snapshot");
        assert_eq!(latest.retention.removed_lines, 0);
        let retained =
            read_capture_snapshot(directory.path(), 100, CaptureScope::Retained).expect("snapshot");
        assert_eq!(retained.retention.removed_lines, 9);
    }

    #[test]
    fn a_latest_run_whose_first_segment_was_pruned_keeps_the_retention_report() {
        let directory = tempfile::tempdir().expect("temp dir");
        write_capture_segment(
            directory.path(),
            "capture-20260813T130500.000Z-c.continued.jsonl",
            &["tail"],
        );
        let retention = ephervex_server::CaptureRetention {
            removed_segments: 1,
            removed_bytes: 10,
            removed_lines: 4,
            earliest_retained_at: None,
        };
        std::fs::write(
            directory.path().join(ephervex_server::CAPTURE_INDEX_FILE),
            serde_json::to_vec(&retention).expect("index"),
        )
        .expect("write index");

        let latest = read_capture_snapshot(directory.path(), 100, CaptureScope::LatestRun)
            .expect("snapshot");
        assert_eq!(texts(&latest), ["tail"]);
        assert_eq!(latest.retention.removed_lines, 4);
    }

    #[test]
    fn a_segment_pruned_after_listing_is_skipped_and_reported_as_lost_only_within_the_scope_read() {
        let directory = tempfile::tempdir().expect("temp dir");
        let gone = directory
            .path()
            .join("capture-20260813T120000.000Z-a.jsonl");
        let kept = directory
            .path()
            .join("capture-20260813T130000.000Z-b.jsonl");
        write_capture_segment(
            directory.path(),
            "capture-20260813T130000.000Z-b.jsonl",
            &["kept"],
        );

        let retained = snapshot_from_segments(
            directory.path(),
            vec![gone.clone(), kept.clone()],
            100,
            CaptureScope::Retained,
        )
        .expect("snapshot");
        assert_eq!(texts(&retained), ["kept"]);
        assert!(retained.pruned_while_reading);

        // A vanished segment of an earlier run is outside the latest run.
        let latest = snapshot_from_segments(
            directory.path(),
            vec![gone, kept],
            100,
            CaptureScope::LatestRun,
        )
        .expect("snapshot");
        assert_eq!(texts(&latest), ["kept"]);
        assert!(!latest.pruned_while_reading);
    }

    #[test]
    fn a_latest_run_that_lost_a_segment_while_read_keeps_the_retention_report() {
        let directory = tempfile::tempdir().expect("temp dir");
        write_capture_segment(
            directory.path(),
            "capture-20260813T130500.000Z-c.continued.jsonl",
            &["tail"],
        );
        let retention = ephervex_server::CaptureRetention {
            removed_segments: 1,
            removed_bytes: 10,
            removed_lines: 4,
            earliest_retained_at: None,
        };
        std::fs::write(
            directory.path().join(ephervex_server::CAPTURE_INDEX_FILE),
            serde_json::to_vec(&retention).expect("index"),
        )
        .expect("write index");
        let start = directory
            .path()
            .join("capture-20260813T130000.000Z-b.jsonl");
        let rest = directory
            .path()
            .join("capture-20260813T130500.000Z-c.continued.jsonl");

        let latest = snapshot_from_segments(
            directory.path(),
            vec![start, rest],
            100,
            CaptureScope::LatestRun,
        )
        .expect("snapshot");

        assert_eq!(latest.retention.removed_lines, 4);
        assert!(latest.pruned_while_reading);
    }

    #[test]
    fn a_complete_snapshot_is_not_reported_as_lost_while_reading() {
        let directory = tempfile::tempdir().expect("temp dir");
        write_capture_segment(
            directory.path(),
            "capture-20260813T120000.000Z-a.jsonl",
            &["only"],
        );
        let snapshot = read_capture_snapshot(directory.path(), 100, CaptureScope::LatestRun)
            .expect("snapshot");
        assert!(!snapshot.pruned_while_reading);
    }

    #[test]
    fn an_imported_client_without_its_retained_recipe_is_refused_before_publication() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let client = app
            .registry_for_services()
            .create_client(
                ephervex_storage::NewClient::new("imported", "1.20.1", LoaderSelection::vanilla())
                    .with_source(ephervex_storage::ImportSource::imported(
                        ImportSourceKind::ModrinthPack,
                        "deleted.mrpack",
                    )),
            )
            .expect("client");
        app.registry_for_services()
            .publish_client(&client)
            .expect("publish");
        let mut server = app
            .registry_for_services()
            .prepare_server(NewServer::linked("linked", client.id))
            .expect("prepare");

        let error = app
            .linked_server_recipe(&mut server, &UnknownServerFiles::default())
            .expect_err("missing desired state is not an empty pack");
        assert!(matches!(
            error,
            CoreError::Pack(PackError::RecipeMissing { .. })
        ));
        assert!(app.list_servers().expect("servers").is_empty());
        assert!(!server.root.exists());
    }

    #[test]
    fn a_linked_server_is_checked_against_the_loader_the_index_row_lags_behind() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let old = LoaderSelection::exact(ephervex_model::LoaderKind::NeoForge, "21.1.100");
        let new = LoaderSelection::exact(ephervex_model::LoaderKind::NeoForge, "21.1.172");
        let client = app
            .registry_for_services()
            .create_client(ephervex_storage::NewClient::new("client", "1.21.1", old))
            .expect("client");
        app.registry_for_services()
            .publish_client(&client)
            .expect("publish");
        let mut committed = client.clone();
        committed.loader = new.clone();
        ephervex_storage::metadata::write_client_metadata(&client.root, &committed)
            .expect("canonical write");
        SourceStore::new(ephervex_storage::metadata::source_dir(&client.root))
            .write_recipe(&PackRecipe::for_manual_instance(
                "client".to_owned(),
                "1.21.1".to_owned(),
                new.clone(),
            ))
            .expect("recipe");
        let mut server = app
            .registry_for_services()
            .prepare_server(NewServer::linked("linked", client.id))
            .expect("prepare");
        assert_eq!(server.loader, new);

        let (_, recipe) = app
            .linked_server_recipe(&mut server, &UnknownServerFiles::default())
            .expect("the recipe matches the committed client")
            .expect("linked");

        assert_eq!(recipe.loader, new);
    }

    /// Runs a stand-in for `server`'s process that prints the `motd` it read
    /// at start as `read:<motd>` and stops on `stop`.
    async fn run_stand_in(
        server: &ServerRecord,
    ) -> (
        ephervex_server::ServerEvents,
        tokio::task::JoinHandle<CoreResult<ephervex_server::ServerExit>>,
    ) {
        let (observer, mut events) = ServerObserver::channel();
        let prepared = PreparedServerStart {
            history: None,
            command: ephervex_server::ServerCommand {
                java: PathBuf::from("/bin/sh"),
                arguments: vec![
                    "-c".to_owned(),
                    "sed -n 's/^motd=/read:/p' server.properties; echo up; \
                     while read -r line; do [ \"$line\" = stop ] && exit 0; done"
                        .to_owned(),
                ],
                working_directory: ephervex_storage::metadata::server_game_dir(&server.root),
            },
            root: server.root.clone(),
            capture: server.root.join("capture"),
            operation: OperationReporter::silent("test-server-properties").id(),
            claim: None,
        };
        let run = tokio::spawn(async move {
            App::run_prepared_server(prepared, &observer, Hosting::Attached).await
        });
        wait_for_line(&mut events, "up").await;
        (events, run)
    }

    async fn wait_for_line(events: &mut ephervex_server::ServerEvents, text: &str) {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while let Some(event) = events.recv().await {
                if let ephervex_server::ServerEvent::Output(line) = event
                    && line.text == text
                {
                    return;
                }
            }
            panic!("the run ended before printing {text:?}");
        })
        .await
        .unwrap_or_else(|_| panic!("the stand-in printed {text:?}"));
    }

    #[tokio::test]
    async fn properties_saved_while_running_wait_for_a_restart_and_never_restart_the_server() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let stored = app
            .set_server_properties(
                server.id,
                server.network.clone(),
                &[("motd".to_owned(), "before".to_owned())],
            )
            .expect("stopped save");
        assert_eq!(stored.takes_effect, PropertiesTakeEffect::NextStart);
        let (mut events, run) = run_stand_in(&server).await;

        let saved = app
            .set_server_properties(
                server.id,
                server.network.clone(),
                &[("motd".to_owned(), "after".to_owned())],
            )
            .expect("running save");

        assert_eq!(saved.takes_effect, PropertiesTakeEffect::Restart);
        assert_eq!(
            app.server_status(server.id)
                .expect("status")
                .properties_awaiting_restart,
            ["motd"]
        );
        let file = std::fs::read_to_string(server_properties_path(&server)).expect("file");
        assert!(file.contains("motd=after"), "{file}");
        assert!(
            std::iter::from_fn(|| events.try_recv().ok())
                .all(|event| !matches!(event, ephervex_server::ServerEvent::Restarting)),
            "saving did not restart the server"
        );

        let changed_port = ServerNetworkSettings {
            port: server.network.port + 1,
            ..server.network.clone()
        };
        let refused = app
            .set_server_properties(server.id, changed_port, &[])
            .expect_err("network while running");
        assert_eq!(
            refused.message_id(),
            "error-server-network-change-while-running"
        );
        assert_eq!(
            app.server(server.id).expect("record").network,
            server.network
        );

        assert!(matches!(
            send_control(&server.root, &ControlAction::Restart)
                .await
                .expect("restart"),
            ControlResponse::Restarted { .. }
        ));
        wait_for_line(&mut events, "read:after").await;
        assert!(
            app.server_status(server.id)
                .expect("status")
                .properties_awaiting_restart
                .is_empty()
        );
        assert!(matches!(
            send_control(&server.root, &ControlAction::Stop)
                .await
                .expect("stop"),
            ControlResponse::Exited(_)
        ));
        run.await.expect("join").expect("run");
    }

    #[test]
    fn a_value_its_catalog_key_does_not_accept_is_refused_before_anything_is_written() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let path = server_properties_path(&server);
        let before = std::fs::read(&path).ok();

        let single = app
            .set_server_property(server.id, "view-distance", "64")
            .expect_err("out of range");
        let grouped = app
            .set_server_properties(
                server.id,
                server.network.clone(),
                &[
                    ("motd".to_owned(), "fine".to_owned()),
                    ("pvp".to_owned(), "maybe".to_owned()),
                ],
            )
            .expect_err("not a toggle");

        for error in [single, grouped] {
            assert_eq!(
                error.message_id(),
                "error-server-property-invalid",
                "{error}"
            );
        }
        assert_eq!(std::fs::read(&path).ok(), before);
        app.set_server_property(server.id, "some-mod-key", "anything")
            .expect("a key outside the catalog is not interpreted");
    }

    #[test]
    fn defaults_fill_only_the_keys_a_new_servers_file_does_not_hold() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join(SERVER_PROPERTIES_FILE);
        std::fs::write(&path, "# from the pack\nmotd=Pack server\n").expect("pack file");
        let defaults = BTreeMap::from([
            ("motd".to_owned(), "Default server".to_owned()),
            ("view-distance".to_owned(), "16".to_owned()),
            ("difficulty".to_owned(), "peaceful".to_owned()),
            ("server-port".to_owned(), "25570".to_owned()),
            ("key-from-a-newer-build".to_owned(), "x".to_owned()),
        ]);

        fill_property_defaults(&path, &defaults).expect("fill");

        let document = read_properties(&path).expect("properties");
        assert_eq!(document.get("motd").as_deref(), Some("Pack server"));
        assert_eq!(document.get("view-distance").as_deref(), Some("16"));
        assert_eq!(document.get("difficulty").as_deref(), Some("0"));
        assert_eq!(document.get("server-port"), None);
        assert_eq!(document.get("key-from-a-newer-build"), None);
        assert!(
            std::fs::read_to_string(&path)
                .expect("file")
                .starts_with("# from the pack\n")
        );
    }

    #[test]
    fn property_defaults_take_only_catalog_keys_with_values_they_accept() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut app = test_app(directory.path());
        for (key, value) in [("server-port", "25570"), ("view-distance", "99")] {
            let error = app
                .set_server_property_defaults(BTreeMap::from([(key.to_owned(), value.to_owned())]))
                .expect_err("refused");
            assert_eq!(error.message_id(), "error-server-property-invalid", "{key}");
        }
        assert!(app.server_property_defaults().is_empty());

        let defaults = BTreeMap::from([("level-type".to_owned(), "minecraft:flat".to_owned())]);
        app.set_server_property_defaults(defaults.clone())
            .expect("stored");
        assert_eq!(app.server_property_defaults(), &defaults);

        // As a newer build would have stored it, for a key this one does not know.
        app.mutate_config(|config| {
            config
                .server_defaults
                .properties
                .insert("key-from-a-newer-build".to_owned(), "x".to_owned());
        })
        .expect("newer default");
        let mut edited = app.server_property_defaults().clone();
        edited.insert("view-distance".to_owned(), "16".to_owned());
        app.set_server_property_defaults(edited.clone())
            .expect("a kept default does not block the others");
        assert_eq!(app.server_property_defaults(), &edited);
    }

    #[test]
    fn a_stopped_save_keeps_values_saved_while_running_and_wins_where_both_set_one() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let path = server_properties_path(&server);
        ephervex_server::save_while_running(
            &server.root,
            &path,
            &[
                ("motd".to_owned(), "while running".to_owned()),
                ("pvp".to_owned(), "false".to_owned()),
            ],
        )
        .expect("running save");
        // The server wrote its own copy back before it stopped.
        std::fs::write(&path, "motd=original\npvp=true\n").expect("overwrite");
        assert_eq!(
            app.server_properties_at_next_start(server.id)
                .expect("next start")
                .get("pvp")
                .as_deref(),
            Some("false")
        );

        let saved = app
            .set_server_properties(
                server.id,
                server.network.clone(),
                &[("motd".to_owned(), "stopped".to_owned())],
            )
            .expect("stopped save");

        assert_eq!(saved.takes_effect, PropertiesTakeEffect::NextStart);
        let document = app.server_properties(server.id).expect("properties");
        assert_eq!(document.get("motd").as_deref(), Some("stopped"));
        assert_eq!(document.get("pvp").as_deref(), Some("false"));
        assert!(
            PendingProperties::read(&server.root)
                .expect("kept")
                .is_empty()
        );
    }

    fn scaffolded_server(app: &App) -> ServerRecord {
        app.registry_for_services()
            .create_server(NewServer::new(
                "Canonical Server",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("scaffold")
    }

    #[test]
    fn rename_keeps_canonical_settings_the_index_copy_lags_behind() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let mut canonical = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        canonical.network.port = 25_599;
        canonical.java_override = Some(JavaOverride::new("/opt/java/bin/java"));
        ephervex_storage::metadata::write_server_metadata(&server.root, &canonical)
            .expect("write canonical metadata only");

        app.rename_server(server.id, "Renamed").expect("rename");

        let after = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        assert_eq!(after.name, "Renamed");
        assert_eq!(after.network.port, 25_599);
        assert_eq!(after.java_override, canonical.java_override);
        assert_eq!(app.server(server.id).expect("index").network.port, 25_599);
    }

    #[test]
    fn rename_refuses_corrupt_canonical_metadata_and_leaves_it_untouched() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let path = ephervex_storage::metadata::server_metadata_path(&server.root);
        std::fs::write(&path, b"{ not json").expect("corrupt the metadata");

        app.rename_server(server.id, "Renamed")
            .expect_err("corrupt metadata blocks the rename");

        assert_eq!(std::fs::read(&path).expect("read"), b"{ not json");
        assert_eq!(
            app.server(server.id).expect("index").name,
            "Canonical Server"
        );
    }

    #[test]
    fn rename_refuses_missing_canonical_metadata_without_recreating_it() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let path = ephervex_storage::metadata::server_metadata_path(&server.root);
        std::fs::remove_file(&path).expect("remove the metadata");

        app.rename_server(server.id, "Renamed")
            .expect_err("missing metadata blocks the rename");

        assert!(!path.exists());
    }

    #[test]
    fn recording_attention_refuses_corrupt_canonical_metadata_and_leaves_it_untouched() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let path = ephervex_storage::metadata::server_metadata_path(&server.root);
        std::fs::write(&path, b"{ not json").expect("corrupt the metadata");

        app.add_server_attention(server.id, AttentionReason::InterruptedMutation)
            .expect_err("corrupt metadata blocks the write");

        assert_eq!(std::fs::read(&path).expect("read"), b"{ not json");
    }

    #[test]
    fn recording_attention_keeps_canonical_settings_the_index_copy_lags_behind() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let mut canonical = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        canonical.network.port = 25_599;
        ephervex_storage::metadata::write_server_metadata(&server.root, &canonical)
            .expect("write canonical metadata only");

        app.add_server_attention(server.id, AttentionReason::InterruptedMutation)
            .expect("record attention");

        let after = ephervex_storage::metadata::read_server_metadata(&server.root)
            .expect("canonical metadata");
        assert_eq!(after.network.port, 25_599);
        assert!(
            after
                .attention
                .contains(&AttentionReason::InterruptedMutation)
        );
    }

    #[test]
    fn a_linked_servers_entry_follows_it_through_a_rename_and_a_deletion() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let client = app
            .registry_for_services()
            .create_client(ephervex_storage::NewClient::new(
                "Repro Client",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("client");
        app.registry_for_services()
            .publish_client(&client)
            .expect("publish");
        let server = app
            .registry_for_services()
            .create_server(NewServer::linked("Repro Server", client.id))
            .expect("create");

        let servers_dat =
            ephervex_storage::metadata::client_game_dir(&client.root).join("servers.dat");
        assert!(
            !servers_dat.exists(),
            "creating the server alone does not touch the client yet"
        );

        let renamed = app
            .rename_server(server.id, "Renamed Repro Server")
            .expect("rename")
            .record;
        let entry = read_managed_entry(&servers_dat, renamed.id);
        assert_eq!(
            entry.get("name"),
            Some(&Value::String("Renamed Repro Server".to_owned()))
        );
        assert_eq!(
            entry.get("ip"),
            Some(&Value::String("127.0.0.1:25565".to_owned()))
        );

        app.delete_server(server.id, FileDisposition::Remove)
            .expect("delete");
        assert!(
            find_managed_entry(&servers_dat, server.id).is_none(),
            "deleting the server removes its entry, not just the record"
        );
    }

    /// A client with a linked server, the way a user would have them before
    /// the game ever saved its server list.
    fn linked_server_in_client_with_entry(app: &App) -> (PathBuf, ServerRecord) {
        let client = app
            .registry_for_services()
            .create_client(ephervex_storage::NewClient::new(
                "Repro Client",
                "1.20.1",
                LoaderSelection::vanilla(),
            ))
            .expect("client");
        app.registry_for_services()
            .publish_client(&client)
            .expect("publish");
        let server = app
            .registry_for_services()
            .create_server(NewServer::linked("Repro Server", client.id))
            .expect("create");
        app.sync_linked_server_list(&server, None);
        let servers_dat =
            ephervex_storage::metadata::client_game_dir(&client.root).join("servers.dat");
        (servers_dat, server)
    }

    /// Rewrites `servers.dat` the way Minecraft saves its server list: every
    /// entry keeps only its own fields, so the hidden id is lost.
    fn strip_managed_ids(path: &Path) {
        let bytes = std::fs::read(path).expect("read servers.dat");
        let mut root: std::collections::HashMap<String, Value> =
            fastnbt::from_bytes(&bytes).expect("valid nbt");
        let Some(Value::List(list)) = root.get_mut("servers") else {
            panic!("no servers list");
        };
        for item in list.iter_mut() {
            if let Value::Compound(fields) = item {
                fields.remove("ephervexLinkedServerId");
            }
        }
        std::fs::write(path, fastnbt::to_bytes(&root).expect("encode")).expect("write servers.dat");
    }

    fn listed_entries(path: &Path) -> Vec<(String, String)> {
        let bytes = std::fs::read(path).expect("read servers.dat");
        let root: std::collections::HashMap<String, Value> =
            fastnbt::from_bytes(&bytes).expect("valid nbt");
        let Some(Value::List(list)) = root.get("servers") else {
            panic!("no servers list");
        };
        list.iter()
            .map(|item| {
                let Value::Compound(fields) = item else {
                    panic!("not a compound");
                };
                let text = |key: &str| match fields.get(key) {
                    Some(Value::String(value)) => value.clone(),
                    _ => panic!("missing {key}"),
                };
                (text("name"), text("ip"))
            })
            .collect()
    }

    #[test]
    fn a_rename_updates_the_one_entry_after_the_game_dropped_its_hidden_id() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let (servers_dat, server) = linked_server_in_client_with_entry(&app);
        strip_managed_ids(&servers_dat);

        app.rename_server(server.id, "Renamed Repro Server")
            .expect("rename");

        assert_eq!(
            listed_entries(&servers_dat),
            vec![(
                "Renamed Repro Server".to_owned(),
                "127.0.0.1:25565".to_owned()
            )]
        );
    }

    #[test]
    fn a_port_change_updates_the_one_entry_after_the_game_dropped_its_hidden_id() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let (servers_dat, server) = linked_server_in_client_with_entry(&app);
        strip_managed_ids(&servers_dat);

        app.update_server_network(
            server.id,
            &ServerNetworkChange {
                port: Some(25_571),
                ..ServerNetworkChange::default()
            },
        )
        .expect("port change");

        assert_eq!(
            listed_entries(&servers_dat),
            vec![("Repro Server".to_owned(), "127.0.0.1:25571".to_owned())]
        );
    }

    #[test]
    fn deleting_a_server_removes_the_output_it_captured() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let server = scaffolded_server(&app);
        let capture = app.paths().server_capture_dir(server.id);
        std::fs::create_dir_all(&capture).expect("capture directory");
        write_capture_segment(
            &capture,
            "capture-20260813T120000.000Z-a.jsonl",
            &["Starting net.minecraft.server.Main"],
        );

        app.delete_server(server.id, FileDisposition::Remove)
            .expect("delete");

        assert!(!capture.exists());
    }

    #[test]
    fn deleting_a_server_removes_its_entry_after_the_game_dropped_its_hidden_id() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = test_app(directory.path());
        let (servers_dat, server) = linked_server_in_client_with_entry(&app);
        strip_managed_ids(&servers_dat);

        app.delete_server(server.id, FileDisposition::Remove)
            .expect("delete");

        assert!(listed_entries(&servers_dat).is_empty());
    }

    /// The one entry `sync_entry`/`remove_entry` manage in a client's
    /// `servers.dat`, found by the hidden id they tag it with.
    fn find_managed_entry(
        path: &Path,
        server: ServerId,
    ) -> Option<std::collections::HashMap<String, Value>> {
        let bytes = std::fs::read(path).ok()?;
        let root: std::collections::HashMap<String, Value> = fastnbt::from_bytes(&bytes).ok()?;
        let Value::List(list) = root.get("servers")? else {
            return None;
        };
        list.iter().find_map(|item| {
            let Value::Compound(fields) = item else {
                return None;
            };
            (fields.get("ephervexLinkedServerId") == Some(&Value::String(server.to_string())))
                .then(|| fields.clone())
        })
    }

    fn read_managed_entry(
        path: &Path,
        server: ServerId,
    ) -> std::collections::HashMap<String, Value> {
        find_managed_entry(path, server).expect("the managed entry is present")
    }

    #[test]
    fn a_failed_staged_creation_rolls_back_every_materialization_stage() {
        let directory = tempfile::tempdir().expect("temp dir");
        for (index, artifact) in [
            "server/minecraft_server.jar",
            "server/mods/managed.jar",
            "server/config/from-server-override.toml",
            ".launcher/source/recipe.json",
        ]
        .into_iter()
        .enumerate()
        {
            let final_root = directory.path().join(format!("server-{index}"));
            let staging = staging_root(&final_root);
            let cleanup = StagingCleanup::claim(staging.clone()).expect("claim staging");
            let path = staging.join(artifact);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            std::fs::write(&path, b"partial").expect("write partial stage");

            drop(cleanup);
            assert!(
                !staging.exists(),
                "staging survived failure after {artifact}"
            );
            assert!(!final_root.exists(), "partial server was published");
        }
    }

    #[test]
    fn claiming_a_staging_root_collects_the_roots_a_dead_launcher_left() {
        let directory = tempfile::tempdir().expect("temp dir");
        let dead = staging_root(&directory.path().join("server-a"));
        drop(ScratchOwner::claim(&dead).expect("claim"));
        std::fs::create_dir_all(dead.join("game")).expect("abandoned staging");
        let live_root = staging_root(&directory.path().join("server-b"));
        let live = StagingCleanup::claim(live_root.clone()).expect("claim");
        std::fs::create_dir_all(live_root.join("game")).expect("live staging");

        let fresh =
            StagingCleanup::claim(staging_root(&directory.path().join("server-c"))).expect("claim");

        assert!(!dead.exists());
        assert!(live_root.join("game").is_dir());
        fresh.disarm();
        live.disarm();
    }

    #[test]
    fn a_failed_install_of_a_scaffolded_linked_server_restores_empty_state() {
        let directory = tempfile::tempdir().expect("temp dir");
        let game = directory.path().join("root/server");
        let source = directory.path().join("root/.launcher/source");
        let cleanup = InstallationCleanup::new(game.clone(), Some(source.clone()));
        std::fs::create_dir_all(&game).expect("game");
        std::fs::create_dir_all(&source).expect("source");
        std::fs::write(game.join("base.jar"), b"base").expect("base");
        std::fs::write(source.join("recipe.json"), b"partial").expect("recipe");

        drop(cleanup);
        assert!(!game.exists());
        assert!(!source.exists());
    }
}
