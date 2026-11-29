//! Whether a host is configured correctly for what it runs.
//!
//! A diagnosis reads what Ephervex already knows about a host: which Java
//! would run it and why, the JVM settings layered over it, what its mods'
//! recorded relations require, what the loader logged at its last start, its
//! newest crash, and, when asked, whether its recorded files are intact.
//!
//! Every finding is either a problem, which is objectively incompatible or
//! missing, or a valid customization, which differs from Ephervex's defaults
//! and still works. A customization is never reported as a problem.
//!
//! Nothing here changes a host. A finding may carry a fix, and a fix is only
//! applied through [`App::apply_fix`] after [`App::preview_fix`] has shown
//! exactly what it would change.

use std::path::{Path, PathBuf};

use ephervex_download::OperationReporter;
use ephervex_java::{
    AdvisoryMatch, ExpectedJava, JavaError, JavaPathChoice, JavaRuntime, JavaSourceKind, PinSource,
    RejectionReason,
};
use ephervex_mod_platform::SideSupport;
use ephervex_model::LoaderSelection;
use ephervex_server::EulaStatus;
use ephervex_storage::diagnostics::{MAX_VIEW_BYTES, TextAnchor};
use ephervex_storage::{ClientCommitWarning, DiagnosticKind, ServerCommitWarning};
use tokio_util::sync::CancellationToken;
use tracing::{info, instrument};

use crate::app::{App, JavaPlan, JavaPlanRequest, JavaTarget, PinProbe, PlanRefusal};
use crate::crash_analysis::{LoaderReportedDependency, loader_dependency_failures};
use crate::dependencies::{DeclaredConflict, ImpactedMod, UnmetDependency, UnmetRequirement};
use crate::diagnostics::{DiagnosticRequest, DiagnosticScope};
use crate::error::{CoreError, CoreResult};
use crate::java_status::{
    ExpectedRuntime, HostJavaStatus, JavaInstallOffer, JavaSelectionMode, JavaSelectionState,
    ResolvedJava,
};
use crate::mods::{InstalledHost, ModPresence};
use crate::verify::{
    Integrity, RepairRefusal, RepairReport, SharedArtifactReport, VerificationReport,
};

/// Whether a finding is something to fix or something to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingClass {
    /// Objectively incompatible, missing, or damaged.
    Problem,
    /// Differs from what Ephervex would choose, and still valid.
    Customized,
}

/// Which setting pinned a Java runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaLayer {
    /// This host's own Java override.
    Host,
    /// The launcher-wide preferred Java path.
    Launcher,
}

impl JavaLayer {
    const fn of(source: PinSource) -> Self {
        match source {
            PinSource::InstanceOverride | PinSource::ExplicitRequest => Self::Host,
            PinSource::GlobalPreference => Self::Launcher,
        }
    }

    /// A stable identifier for frontends and the technical report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Launcher => "launcher",
        }
    }
}

/// Why a pinned runtime cannot run this host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JavaMismatch {
    Major { required: u32, found: u32 },
    TooOld { minimum: String, found: String },
    TooNew { maximum: String, found: String },
    Architecture { expected: String, found: String },
}

impl JavaMismatch {
    /// A stable identifier for frontends and `--json`.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Major { .. } => "major",
            Self::TooOld { .. } => "too-old",
            Self::TooNew { .. } => "too-new",
            Self::Architecture { .. } => "architecture",
        }
    }

    pub(crate) fn of(reason: &RejectionReason) -> Self {
        match reason {
            RejectionReason::MajorMismatch { required, found } => Self::Major {
                required: *required,
                found: *found,
            },
            RejectionReason::TooOld { minimum, found } => Self::TooOld {
                minimum: minimum.to_string(),
                found: found.to_string(),
            },
            RejectionReason::TooNew { maximum, found } => Self::TooNew {
                maximum: maximum.to_string(),
                found: found.to_string(),
            },
            RejectionReason::ArchitectureMismatch { expected, found } => Self::Architecture {
                expected: expected.clone(),
                found: found.clone(),
            },
        }
    }
}

impl std::fmt::Display for JavaMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Major { required, found } => write!(f, "needs Java {required}, found {found}"),
            Self::TooOld { minimum, found } => write!(f, "needs at least {minimum}, found {found}"),
            Self::TooNew { maximum, found } => write!(f, "needs at most {maximum}, found {found}"),
            Self::Architecture { expected, found } => write!(f, "needs {expected}, found {found}"),
        }
    }
}

/// Why no Java runtime would be chosen for this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaUnavailable {
    /// Automatic detection is off and nothing is pinned.
    DetectionDisabled,
    /// Nothing installed qualifies and automatic download is off.
    NothingCompatible,
}

impl JavaUnavailable {
    /// A stable identifier for frontends and `--json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DetectionDisabled => "detection-disabled",
            Self::NothingCompatible => "nothing-compatible",
        }
    }
}

/// A runtime a diagnosis found or would choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaRuntimeSummary {
    pub version: String,
    /// The feature release the version names.
    pub major: u32,
    pub path: PathBuf,
    /// Ephervex downloaded and manages it.
    pub managed: bool,
    /// The `java.vendor` the runtime reported, exact.
    pub vendor: String,
    /// The `os.arch` the runtime reported, exact.
    pub arch: String,
    /// The most authoritative source the runtime was found through.
    pub source: JavaSourceKind,
}

impl JavaRuntimeSummary {
    fn of(plan: &JavaPlan) -> Self {
        Self::of_runtime(&plan.runtime)
    }

    pub(crate) fn of_runtime(runtime: &JavaRuntime) -> Self {
        Self {
            version: runtime.version_string.clone(),
            major: runtime.version.major,
            path: runtime.executable.clone(),
            managed: runtime.is_managed(),
            vendor: runtime.vendor.clone(),
            arch: runtime.arch.clone(),
            source: runtime.primary_source(),
        }
    }
}

/// A shared launch file whose bytes are wrong, and where it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DamagedSharedFile {
    /// What it is: a library coordinate, or the client jar.
    pub name: PathBuf,
    /// Where it is on disk, so it can be found. Taken from the same plan that
    /// named it.
    pub stored_at: Option<PathBuf>,
}

/// One thing a diagnosis found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindingKind {
    /// Minecraft EULA consent is missing, so every server start is refused
    /// before a process exists.
    EulaNotAccepted {
        /// The recorded consent exists and cannot be read as valid.
        malformed: bool,
    },
    /// The newest crash report was written after the last start.
    RecentCrash {
        report: String,
        /// The thrown type and its message, exact.
        failure: Option<String>,
        /// Mods the report named or placed in the failing stack.
        suspects: Vec<String>,
        client_code_on_server: bool,
    },
    /// Forge or NeoForge refused to load without this dependency.
    LoaderReportedDependency(LoaderReportedRequirement),
    /// A pinned runtime cannot run this host.
    JavaIncompatible {
        layer: JavaLayer,
        path: PathBuf,
        required_major: u32,
        mismatch: JavaMismatch,
    },
    /// A pinned path is not a Java runtime that can be run.
    JavaUnusable {
        layer: JavaLayer,
        path: PathBuf,
    },
    JavaUnavailable {
        required_major: u32,
        reason: JavaUnavailable,
    },
    /// The runtime the host would run with is a build a known security
    /// advisory affects on this machine.
    JavaVulnerable {
        runtime: JavaRuntimeSummary,
        advisory: AdvisoryMatch,
        /// Ephervex manages the runtime and its release has a fixed build, so
        /// the next launch replaces it with the current build first.
        replaced_at_launch: bool,
    },
    /// A required mod is turned off.
    DependencyDisabled(UnmetRequirement),
    /// A required mod is not installed.
    DependencyMissing(UnmetRequirement),
    /// A server lacks a mod its catalog says never runs on a server, so the
    /// mods that require it are most likely client-only.
    DependentProbablyClientOnly(UnmetRequirement),
    DeclaredConflict(DeclaredConflict),
    /// Recorded files are absent or damaged.
    ManagedFilesDamaged {
        /// Can be fetched again from a recorded source.
        repairable: Vec<(PathBuf, Integrity)>,
        /// Nothing recorded says where to fetch them.
        unrepairable: Vec<(PathBuf, Integrity)>,
    },
    /// Shared launch files are present with the wrong bytes.
    SharedFilesDamaged {
        files: Vec<DamagedSharedFile>,
    },
    /// A pinned runtime that satisfies every requirement.
    JavaCustomized {
        layer: JavaLayer,
        runtime: JavaRuntimeSummary,
        required_major: u32,
    },
    JvmArgumentsCustomized {
        layer: JavaLayer,
        count: usize,
    },
    MemoryCustomized {
        min_mib: Option<u32>,
        max_mib: Option<u32>,
    },
    /// Jars in `mods/` that nothing recorded.
    HandPlacedMods {
        names: Vec<String>,
    },
    /// Recorded mods the user took out of `mods/`, each kept so it can be
    /// restored.
    ModsPutAside {
        files: Vec<PathBuf>,
    },
}

impl FindingKind {
    #[must_use]
    pub const fn class(&self) -> FindingClass {
        match self {
            Self::EulaNotAccepted { .. }
            | Self::RecentCrash { .. }
            | Self::LoaderReportedDependency(_)
            | Self::JavaIncompatible { .. }
            | Self::JavaUnusable { .. }
            | Self::JavaUnavailable { .. }
            | Self::JavaVulnerable { .. }
            | Self::DependencyDisabled(_)
            | Self::DependencyMissing(_)
            | Self::DependentProbablyClientOnly(_)
            | Self::DeclaredConflict(_)
            | Self::ManagedFilesDamaged { .. }
            | Self::SharedFilesDamaged { .. } => FindingClass::Problem,
            Self::JavaCustomized { .. }
            | Self::JvmArgumentsCustomized { .. }
            | Self::MemoryCustomized { .. }
            | Self::HandPlacedMods { .. }
            | Self::ModsPutAside { .. } => FindingClass::Customized,
        }
    }
}

/// One dependency Forge or NeoForge refused to start without, with every mod
/// that asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderReportedRequirement {
    /// The mod id that is missing or at the wrong version.
    pub mod_id: String,
    /// The version found, or `None` when nothing was installed.
    pub actual: Option<String>,
    /// Each asking mod and the range it declared, exact, in the loader's order.
    pub requests: Vec<LoaderRequest>,
    /// The one range every request accepts, when that can be worked out with
    /// certainty. Otherwise the requests' own ranges are what to show.
    pub accepted_range: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderRequest {
    pub requested_by: String,
    pub expected_range: String,
}

impl LoaderReportedRequirement {
    /// The loader's lines, one requirement per missing mod.
    fn grouped(reports: Vec<LoaderReportedDependency>) -> Vec<Self> {
        let mut grouped: Vec<Self> = Vec::new();
        for report in reports {
            let request = LoaderRequest {
                requested_by: report.requested_by,
                expected_range: report.expected_range,
            };
            match grouped
                .iter_mut()
                .find(|known| known.mod_id == report.mod_id && known.actual == report.actual)
            {
                Some(known) if known.requests.contains(&request) => {}
                Some(known) => known.requests.push(request),
                None => grouped.push(Self {
                    mod_id: report.mod_id,
                    actual: report.actual,
                    requests: vec![request],
                    accepted_range: None,
                }),
            }
        }
        for requirement in &mut grouped {
            requirement.accepted_range = crate::loader_version_range::narrowest_range(
                requirement
                    .requests
                    .iter()
                    .map(|request| request.expected_range.as_str()),
            );
        }
        grouped
    }

    /// Every range asked for, each with the mods that asked for it. When one
    /// range satisfies them all, that range and everyone who asked.
    #[must_use]
    pub fn ranges_asked_for(&self) -> Vec<(String, Vec<String>)> {
        let by = |range: Option<&str>| -> Vec<String> {
            let mut names: Vec<String> = Vec::new();
            for request in &self.requests {
                if range.is_none_or(|range| range == request.expected_range)
                    && !names.contains(&request.requested_by)
                {
                    names.push(request.requested_by.clone());
                }
            }
            names
        };
        if let Some(range) = &self.accepted_range {
            return vec![(range.clone(), by(None))];
        }
        let mut ranges: Vec<(String, Vec<String>)> = Vec::new();
        for request in &self.requests {
            if !ranges
                .iter()
                .any(|(range, _)| *range == request.expected_range)
            {
                ranges.push((
                    request.expected_range.clone(),
                    by(Some(&request.expected_range)),
                ));
            }
        }
        ranges
    }

    fn versions_asked_for(&self) -> String {
        self.ranges_asked_for()
            .into_iter()
            .map(|(range, by)| format!("{range} (asked by {})", by.join(", ")))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// A change Diagnostics can preview and then apply on request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticFix {
    /// Turn these mods on, dependencies first.
    EnableMods(Vec<PathBuf>),
    /// Turn these mods off, dependents first.
    DisableMods(Vec<PathBuf>),
    /// Remove this host's Java override so automatic selection applies, or the
    /// launcher preference when one is set.
    UseAutomaticJava,
    /// Pin this host to this exact runtime executable.
    PinJava(PathBuf),
    /// Fetch these recorded files again from their recorded sources.
    RestoreFiles(Vec<PathBuf>),
    /// Bring back these files the user put aside, from the copies kept of
    /// them.
    RestorePutAside(Vec<PathBuf>),
}

impl DiagnosticFix {
    /// Whether this fix changes which mods load, which an isolation session
    /// owns while it runs.
    const fn touches_mods(&self) -> bool {
        matches!(
            self,
            Self::EnableMods(_)
                | Self::DisableMods(_)
                | Self::RestoreFiles(_)
                | Self::RestorePutAside(_)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: FindingKind,
    /// A safe change that addresses it, when one can be determined.
    pub fix: Option<DiagnosticFix>,
}

impl Finding {
    #[must_use]
    pub const fn class(&self) -> FindingClass {
        self.kind.class()
    }
}

/// How the Java check went.
#[derive(Debug)]
pub enum JavaCheck {
    /// This runtime would run the host.
    Selected {
        required_major: u32,
        runtime: JavaRuntimeSummary,
        /// The setting that pinned it, or `None` for automatic selection.
        layer: Option<JavaLayer>,
    },
    /// Nothing is installed yet; Ephervex downloads this major at launch.
    DownloadsAtLaunch { required_major: u32 },
    /// No runtime would be chosen. The findings say why.
    Refused {
        required_major: Option<u32>,
        /// The pinned runtime that was refused, when it could be identified.
        attempted: Option<JavaRuntimeSummary>,
    },
    /// The check itself could not run.
    Failed(Box<CoreError>),
}

impl JavaCheck {
    #[must_use]
    pub const fn required_major(&self) -> Option<u32> {
        match self {
            Self::Selected { required_major, .. } | Self::DownloadsAtLaunch { required_major } => {
                Some(*required_major)
            }
            Self::Refused { required_major, .. } => *required_major,
            Self::Failed(_) => None,
        }
    }
}

/// What checking recorded files found, when a diagnosis was asked to.
#[derive(Debug)]
pub struct IntegrityCheck {
    pub files: VerificationReport,
    /// `None` for a server, whose shared launch files are not checked.
    pub shared: Option<Result<SharedArtifactReport, Box<CoreError>>>,
}

/// How many of a host's mods load, and how much is known about them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModCounts {
    pub enabled: usize,
    pub disabled: usize,
    /// Enabled mods whose relations are recorded.
    pub answered: usize,
    /// Enabled mods nothing recorded relations for.
    pub unanswered: usize,
    /// Required projects no catalog could confirm are absent, which are
    /// therefore not reported as missing.
    pub unconfirmed: usize,
}

/// What one diagnosis of a host found.
#[derive(Debug)]
pub struct HostDiagnosis {
    pub host: InstalledHost,
    pub minecraft_version: String,
    pub loader: LoaderSelection,
    pub java: JavaCheck,
    pub mods: ModCounts,
    /// `None` when the diagnosis was not asked to check files.
    pub integrity: Option<IntegrityCheck>,
    /// Whether the last start's log could be read for loader refusals.
    pub loader_log_read: bool,
    /// The newest crash report, when it was written after the last start.
    pub recent_crash: Option<String>,
    /// Problems first, most likely to explain a failure first; then
    /// customizations.
    pub findings: Vec<Finding>,
}

impl HostDiagnosis {
    pub fn problems(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|finding| finding.class() == FindingClass::Problem)
    }

    pub fn customizations(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|finding| finding.class() == FindingClass::Customized)
    }

    /// Whether nothing is wrong. Customizations do not count against it.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.problems().next().is_none() && !matches!(self.java, JavaCheck::Failed(_))
    }
}

/// What a diagnosis should look at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiagnosisRequest {
    /// Hash every recorded file. Real work on a large pack, so a pass run on
    /// its own after a crash leaves it out.
    pub integrity: bool,
    /// Ask catalogs to settle requirements that cannot be proven offline, and
    /// to name missing projects that are known only by id.
    pub ask_catalogs: bool,
}

impl DiagnosisRequest {
    /// Everything a diagnosis can check, as one the user asks for.
    #[must_use]
    pub const fn full() -> Self {
        Self {
            integrity: true,
            ask_catalogs: true,
        }
    }
}

/// One change a fix would make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposedChange {
    Enable {
        name: String,
        logical_path: PathBuf,
    },
    Disable {
        name: String,
        logical_path: PathBuf,
    },
    /// The host's Java selection changes.
    UseJava(Box<JavaChange>),
    Restore {
        logical_path: PathBuf,
    },
}

/// A host's Java selection before and after a change, next to what the host
/// expects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaChange {
    pub current: JavaSelectionState,
    pub proposed: JavaSelectionState,
    pub expected: ExpectedRuntime,
}

/// What applying a fix would do, shown before anything changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixPreview {
    pub fix: DiagnosticFix,
    pub changes: Vec<ProposedChange>,
    /// What stops the fix from being applied right now.
    pub blocked: Option<RepairRefusal>,
}

impl FixPreview {
    /// Whether applying it would change anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

/// What applying a fix did.
#[derive(Debug, Default)]
pub struct FixOutcome {
    /// What changed, by the name the preview showed.
    pub applied: Vec<String>,
    /// What was asked for and did not change, with why.
    pub failed: Vec<(String, CoreError)>,
    /// What the fix would have changed but never reached because the run was
    /// canceled, by the name the preview showed.
    pub skipped: Vec<String>,
    /// For a client change: conditions on the saved metadata the user should
    /// hear about.
    pub client_warnings: Vec<ClientCommitWarning>,
    /// For a server change: conditions on the saved metadata the user should
    /// hear about.
    pub server_warnings: Vec<ServerCommitWarning>,
    /// For a restore: the repair's own report.
    pub repair: Option<RepairReport>,
}

impl FixOutcome {
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.failed.is_empty()
            && self.skipped.is_empty()
            && self.repair.as_ref().is_none_or(RepairReport::is_complete)
    }

    /// Whether the run was canceled before it reached everything it was asked
    /// to change.
    #[must_use]
    pub fn was_canceled(&self) -> bool {
        !self.skipped.is_empty()
    }
}

/// The pieces of a host record a diagnosis reads.
pub(crate) struct HostFacts {
    pub(crate) minecraft_version: String,
    pub(crate) loader: LoaderSelection,
    pub(crate) java_override: Option<PathBuf>,
    pub(crate) jvm_override: Option<ephervex_model::JvmSettings>,
}

impl App {
    /// Reads what a host is configured to run with and what is wrong with it.
    ///
    /// Changes nothing. Offline except for the Java requirement, which uses
    /// cached release metadata and falls back to the compatibility table.
    #[instrument(skip(self, reporter, cancel), fields(host = %host.id()))]
    pub async fn diagnose_host(
        &self,
        host: InstalledHost,
        request: DiagnosisRequest,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<HostDiagnosis> {
        let facts = self.host_facts(host)?;
        reporter.set_stage(Some("operation-stage-checking-java".to_owned()));
        let status = self.assess_java(host, &facts).await?;
        let (java, java_findings) = (status.check, status.findings);
        let (java_problems, mut java_customizations): (Vec<Finding>, Vec<Finding>) = java_findings
            .into_iter()
            .partition(|finding| finding.class() == FindingClass::Problem);

        reporter.set_stage(Some("operation-stage-checking-mods".to_owned()));
        let snapshot = self.host_mod_snapshot(host)?;
        let (requirements, unconfirmed) = self
            .settled_requirements(host, request, reporter, cancel)
            .await?;
        let mods = ModCounts {
            enabled: snapshot
                .mods
                .iter()
                .filter(|entry| entry.presence == ModPresence::Installed)
                .count(),
            disabled: snapshot
                .mods
                .iter()
                .filter(|entry| entry.presence == ModPresence::Disabled)
                .count(),
            answered: requirements.answered,
            unanswered: requirements.unanswered,
            unconfirmed,
        };

        // What the loader refused to start without explains a failure more
        // directly than the crash report it wrote, so it leads. It stays its own
        // evidence: a loader mod id is not a catalog project, however alike
        // their names are.
        // Missing consent refuses every start before anything runs, so it
        // leads over what an earlier run left behind.
        let mut findings: Vec<Finding> = eula_finding(self, host).into_iter().collect();
        let log = self.start_log(host);
        findings.extend(
            log.as_deref()
                .map(|log| LoaderReportedRequirement::grouped(loader_dependency_failures(log)))
                .unwrap_or_default()
                .into_iter()
                .map(|requirement| Finding {
                    kind: FindingKind::LoaderReportedDependency(requirement),
                    fix: None,
                }),
        );
        let recent_crash = self.recent_crash(host, &mut findings);
        findings.extend(java_problems);
        findings.extend(self.relation_findings(host, requirements.unmet));
        findings.extend(requirements.conflicts.into_iter().map(|conflict| Finding {
            kind: FindingKind::DeclaredConflict(conflict),
            fix: None,
        }));

        let integrity = if request.integrity {
            let check = self.check_integrity(host, reporter, cancel).await?;
            findings.extend(integrity_findings(&check));
            Some(check)
        } else {
            None
        };

        findings.append(&mut java_customizations);
        findings.extend(jvm_findings(self, facts.jvm_override.as_ref()));
        findings.extend(hand_placed_finding(&snapshot));

        let diagnosis = HostDiagnosis {
            host,
            minecraft_version: facts.minecraft_version,
            loader: facts.loader,
            java,
            mods,
            integrity,
            loader_log_read: log.is_some(),
            recent_crash,
            findings,
        };
        info!(
            problems = diagnosis.problems().count(),
            customizations = diagnosis.customizations().count(),
            "diagnosed a host's configuration"
        );
        Ok(diagnosis)
    }

    /// What recorded relations say is unmet, settled by the catalogs when
    /// asked, and how many absences are still unproven. Those are left out.
    async fn settled_requirements(
        &self,
        host: InstalledHost,
        request: DiagnosisRequest,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<(crate::dependencies::RequirementProblems, usize)> {
        let mut requirements = self.requirement_problems(host)?;
        if request.ask_catalogs {
            reporter.set_stage(Some("operation-stage-asking-catalogs".to_owned()));
            self.confirm_unmet_requirements(host, &mut requirements, reporter, cancel)
                .await;
        }
        let proven = |unmet: &UnmetRequirement| {
            !matches!(
                unmet.dependency,
                UnmetDependency::Missing { proven: false, .. }
            )
        };
        let before = requirements.unmet.len();
        requirements.unmet.retain(proven);
        let unconfirmed = before - requirements.unmet.len();
        Ok((requirements, unconfirmed))
    }

    /// Shows what a fix would change. Changes nothing.
    pub async fn preview_fix(
        &self,
        host: InstalledHost,
        fix: &DiagnosticFix,
    ) -> CoreResult<FixPreview> {
        let changes = match fix {
            DiagnosticFix::EnableMods(paths) => {
                let snapshot = self.host_mod_snapshot(host)?;
                paths
                    .iter()
                    .filter_map(|path| {
                        snapshot
                            .mods
                            .iter()
                            .find(|entry| {
                                &entry.logical_path == path
                                    && entry.presence == ModPresence::Disabled
                            })
                            .map(|entry| ProposedChange::Enable {
                                name: entry.display_name().to_owned(),
                                logical_path: entry.logical_path.clone(),
                            })
                    })
                    .collect()
            }
            DiagnosticFix::DisableMods(paths) => {
                let snapshot = self.host_mod_snapshot(host)?;
                paths
                    .iter()
                    .filter_map(|path| {
                        snapshot
                            .mods
                            .iter()
                            .find(|entry| {
                                &entry.logical_path == path
                                    && entry.presence == ModPresence::Installed
                            })
                            .map(|entry| ProposedChange::Disable {
                                name: entry.display_name().to_owned(),
                                logical_path: entry.logical_path.clone(),
                            })
                    })
                    .collect()
            }
            DiagnosticFix::UseAutomaticJava => {
                let facts = self.host_facts(host)?;
                if facts.java_override.is_none() {
                    Vec::new()
                } else {
                    vec![self.java_change(host, &facts, None).await?]
                }
            }
            DiagnosticFix::PinJava(path) => {
                let facts = self.host_facts(host)?;
                let unchanged = facts
                    .java_override
                    .as_deref()
                    .is_some_and(|current| current == path.as_path() || same_file(current, path));
                if unchanged {
                    Vec::new()
                } else {
                    vec![self.java_change(host, &facts, Some(path.clone())).await?]
                }
            }
            DiagnosticFix::RestoreFiles(paths) | DiagnosticFix::RestorePutAside(paths) => paths
                .iter()
                .map(|path| ProposedChange::Restore {
                    logical_path: path.clone(),
                })
                .collect(),
        };
        Ok(FixPreview {
            fix: fix.clone(),
            changes,
            blocked: self.change_blocker(host, fix.touches_mods())?,
        })
    }

    /// Applies a fix a preview showed. Reports each change on its own, so a
    /// fix that partly failed says exactly what did and did not change.
    ///
    /// A canceled fix returns what it had already changed together with what it
    /// never reached, in [`FixOutcome::skipped`].
    #[instrument(skip(self, reporter, cancel), fields(host = %host.id()))]
    pub async fn apply_fix(
        &self,
        host: InstalledHost,
        fix: &DiagnosticFix,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<FixOutcome> {
        if let Some(reason) = self.change_blocker(host, fix.touches_mods())? {
            return Err(CoreError::ChangeRefused { reason });
        }
        let mut outcome = FixOutcome::default();
        match fix {
            DiagnosticFix::EnableMods(paths) => {
                let snapshot = self.host_mod_snapshot(host)?;
                let name_of = |path: &PathBuf| {
                    snapshot
                        .mods
                        .iter()
                        .find(|entry| &entry.logical_path == path)
                        .map_or_else(
                            || path.display().to_string(),
                            |entry| entry.display_name().to_owned(),
                        )
                };
                let mut pending = paths.iter();
                while let Some(path) = pending.next() {
                    if cancel.is_cancelled() {
                        outcome.skipped.push(name_of(path));
                        outcome.skipped.extend(pending.map(name_of));
                        break;
                    }
                    let name = name_of(path);
                    match self.set_mod_enabled(host, path, true) {
                        Ok(_) => outcome.applied.push(name),
                        Err(error) => outcome.failed.push((name, error)),
                    }
                }
            }
            DiagnosticFix::DisableMods(paths) => {
                let snapshot = self.host_mod_snapshot(host)?;
                let (names, changes): (Vec<String>, Vec<(PathBuf, bool)>) = paths
                    .iter()
                    .filter_map(|path| {
                        snapshot.mods.iter().find(|entry| {
                            &entry.logical_path == path && entry.presence == ModPresence::Installed
                        })
                    })
                    .map(|entry| {
                        (
                            entry.display_name().to_owned(),
                            (entry.logical_path.clone(), false),
                        )
                    })
                    .unzip();
                if cancel.is_cancelled() {
                    outcome.skipped = names;
                } else if !changes.is_empty() {
                    // One ordered batch that undoes itself when a rename
                    // fails, so what stays on never lacks a mod it needs.
                    match self.set_mods_enabled(host, &changes) {
                        Ok(_) => outcome.applied = names,
                        Err(error) => outcome.failed.push((names.join(", "), error)),
                    }
                }
            }
            DiagnosticFix::UseAutomaticJava => {
                let facts = self.host_facts(host)?;
                let name = facts
                    .java_override
                    .as_ref()
                    .map_or_else(String::new, |path| path.display().to_string());
                self.set_host_java(host, None, name, &mut outcome);
            }
            DiagnosticFix::PinJava(path) => {
                self.set_host_java(
                    host,
                    Some(ephervex_model::JavaOverride::new(path)),
                    path.display().to_string(),
                    &mut outcome,
                );
            }
            // A put-aside file comes back through the same restore, which
            // takes its kept copy first.
            DiagnosticFix::RestoreFiles(paths) | DiagnosticFix::RestorePutAside(paths) => {
                let report = self
                    .repair_host_files(host, Some(paths), reporter, cancel)
                    .await?;
                outcome.applied = report
                    .repaired
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect();
                outcome.skipped = report
                    .skipped
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect();
                outcome.repair = Some(report);
            }
        }
        info!(
            applied = outcome.applied.len(),
            failed = outcome.failed.len(),
            skipped = outcome.skipped.len(),
            "applied a diagnostic fix"
        );
        Ok(outcome)
    }

    pub(crate) fn host_facts(&self, host: InstalledHost) -> CoreResult<HostFacts> {
        Ok(match host {
            InstalledHost::Instance(id) => {
                let record = self.current_client(id)?;
                HostFacts {
                    minecraft_version: record.minecraft_version,
                    loader: record.loader,
                    java_override: record.java_override.map(|java| java.path),
                    jvm_override: record.jvm_override,
                }
            }
            InstalledHost::Server(id) => {
                let record = self.current_server(id)?;
                HostFacts {
                    minecraft_version: record.minecraft_version,
                    loader: record.loader,
                    java_override: record.java_override.map(|java| java.path),
                    jvm_override: record.jvm_override,
                }
            }
        })
    }

    /// What stops a fix from changing this host now.
    fn change_blocker(
        &self,
        host: InstalledHost,
        touches_mods: bool,
    ) -> CoreResult<Option<RepairRefusal>> {
        Ok(match self.mutation_blocker(host)? {
            Some(RepairRefusal::IsolationActive) if !touches_mods => None,
            other => other,
        })
    }

    /// The one Java classification behind both [`App::diagnose_host`] and
    /// [`App::host_java_status`].
    pub(crate) async fn assess_java(
        &self,
        host: InstalledHost,
        facts: &HostFacts,
    ) -> CoreResult<HostJavaStatus> {
        let settings = self.java_settings();
        let pinned_layer = if facts.java_override.is_some() {
            Some(JavaLayer::Host)
        } else if settings.preferred_path.is_some() {
            Some(JavaLayer::Launcher)
        } else {
            None
        };
        let mode = JavaSelectionMode::of_layer(pinned_layer);
        let pinned_path = facts
            .java_override
            .clone()
            .or_else(|| settings.preferred_path.clone());
        let unchecked = |required: &ephervex_java::RequiredJava, error: CoreError| HostJavaStatus {
            host,
            expected: ExpectedRuntime {
                java: ExpectedJava::new(required, &[]),
                loader: facts.loader.kind,
            },
            mode,
            pinned_path: pinned_path.clone(),
            check: JavaCheck::Failed(Box::new(error)),
            findings: Vec::new(),
            install: None,
        };
        let required = match self.required_java(&facts.minecraft_version).await {
            Ok(required) => required,
            Err(error) => {
                let table = self.required_java_or_table(&facts.minecraft_version).await;
                return Ok(unchecked(&table, error));
            }
        };
        let rules =
            match self.loader_java_rules(&facts.minecraft_version, &facts.loader, required.major) {
                Ok(rules) => rules,
                Err(error) => return Ok(unchecked(&required, error)),
            };
        let expected = ExpectedRuntime {
            java: ExpectedJava::new(&required, &rules),
            loader: facts.loader.kind,
        };
        let planned = self
            .resolve_java(
                &facts.minecraft_version,
                required.clone(),
                &facts.loader,
                facts
                    .java_override
                    .clone()
                    .map(ephervex_model::JavaOverride::new),
                facts.jvm_override.clone(),
                &JavaPlanRequest {
                    target: java_target(host),
                    ..JavaPlanRequest::default()
                },
                PinProbe::ReuseInventory,
            )
            .await;
        // Removing this host's own pin is only offered when doing so leads
        // somewhere that works.
        let use_automatic = (pinned_layer == Some(JavaLayer::Host)
            && self
                .java_state(host, facts, None, PinProbe::ReuseInventory)
                .await
                .is_ok_and(|state| state.resolved.is_usable()))
        .then_some(DiagnosticFix::UseAutomaticJava);
        let (check, findings) = match planned {
            Ok(plan) => selected_java(self, &plan, use_automatic),
            Err(refusal) => java_refusal(
                refusal.error,
                refusal.attempted.as_ref(),
                pinned_layer,
                required.major,
                use_automatic,
                settings.auto_download,
            ),
        };
        let install = match &check {
            JavaCheck::DownloadsAtLaunch { .. } | JavaCheck::Refused { .. }
                if !self
                    .installed_java_satisfies(&required, &rules, &settings)
                    .await =>
            {
                Some(JavaInstallOffer {
                    major: expected.major(),
                    maximum_update: expected.java.maximum_update(),
                })
            }
            _ => None,
        };
        Ok(HostJavaStatus {
            host,
            expected,
            mode,
            pinned_path,
            check,
            findings,
            install,
        })
    }

    /// Whether a runtime already on this machine satisfies the requirement.
    ///
    /// Reads the cached inventory, and scans for one only where automatic
    /// detection allows it. Nothing known counts as nothing installed.
    async fn installed_java_satisfies(
        &self,
        required: &ephervex_java::RequiredJava,
        rules: &[ephervex_java::VersionBound],
        settings: &ephervex_java::GlobalJavaSettings,
    ) -> bool {
        let inventory = if settings.auto_detect {
            self.java_runtimes().await.ok()
        } else {
            self.cached_java()
        };
        let rules: Vec<&dyn ephervex_java::JavaCompatibilityRule> = rules
            .iter()
            .map(|rule| rule as &dyn ephervex_java::JavaCompatibilityRule)
            .collect();
        inventory.is_some_and(|inventory| {
            inventory.runtimes.iter().any(|runtime| {
                ephervex_java::evaluate_runtime(runtime, required, &rules).is_accepted()
            })
        })
    }

    /// The Java a release needs, falling back to the table when the metadata
    /// cannot be read.
    pub(crate) async fn required_java_or_table(
        &self,
        minecraft_version: &str,
    ) -> ephervex_java::RequiredJava {
        match self.required_java(minecraft_version).await {
            Ok(required) => required,
            Err(_) => ephervex_java::RequiredJava::from_table(
                &ephervex_minecraft::MinecraftVersionId::parse(minecraft_version),
            ),
        }
    }

    /// Stores a host's Java override, leaving its JVM settings as its claimed
    /// record holds them, and records the result under `name`.
    fn set_host_java(
        &self,
        host: InstalledHost,
        java_override: Option<ephervex_model::JavaOverride>,
        name: String,
        outcome: &mut FixOutcome,
    ) {
        let result = match host {
            InstalledHost::Instance(id) => self
                .set_client_java_override(id, java_override)
                .map(|committed| outcome.client_warnings = committed.warnings),
            InstalledHost::Server(id) => self
                .set_server_java_override(id, java_override)
                .map(|committed| outcome.server_warnings = committed.warnings),
        };
        match result {
            Ok(()) => outcome.applied.push(name),
            Err(error) => outcome.failed.push((name, error)),
        }
    }

    /// The change from a host's current Java selection to `java_override`,
    /// each side probed as a launch would probe it.
    async fn java_change(
        &self,
        host: InstalledHost,
        facts: &HostFacts,
        java_override: Option<PathBuf>,
    ) -> CoreResult<ProposedChange> {
        let rules = self.host_java_rules(facts).await?;
        Ok(ProposedChange::UseJava(Box::new(JavaChange {
            current: self
                .java_state(host, facts, facts.java_override.clone(), PinProbe::Fresh)
                .await?,
            proposed: self
                .java_state(host, facts, java_override, PinProbe::Fresh)
                .await?,
            expected: rules.expected(facts.loader.kind),
        })))
    }

    /// What a host would run with if its own override were `java_override`,
    /// everything else as stored.
    pub(crate) async fn java_state(
        &self,
        host: InstalledHost,
        facts: &HostFacts,
        java_override: Option<PathBuf>,
        probe: PinProbe,
    ) -> CoreResult<JavaSelectionState> {
        let settings = self.java_settings();
        let mode = JavaSelectionMode::of_layer(if java_override.is_some() {
            Some(JavaLayer::Host)
        } else if settings.preferred_path.is_some() {
            Some(JavaLayer::Launcher)
        } else {
            None
        });
        let required = self.required_java(&facts.minecraft_version).await?;
        let planned = self
            .resolve_java(
                &facts.minecraft_version,
                required,
                &facts.loader,
                java_override.map(ephervex_model::JavaOverride::new),
                facts.jvm_override.clone(),
                &JavaPlanRequest {
                    target: java_target(host),
                    ..JavaPlanRequest::default()
                },
                probe,
            )
            .await;
        let resolved = match planned {
            Ok(plan) => ResolvedJava::Runtime {
                runtime: JavaRuntimeSummary::of(&plan),
                rejection: None,
            },
            Err(refusal) => {
                let PlanRefusal { error, attempted } = *refusal;
                match (error, attempted) {
                    (
                        CoreError::Java(JavaError::PinnedRuntimeIncompatible { rejection, .. }),
                        Some(runtime),
                    ) => ResolvedJava::Runtime {
                        runtime: JavaRuntimeSummary::of_runtime(&runtime),
                        rejection: Some(JavaMismatch::of(&rejection.reason)),
                    },
                    (CoreError::Java(JavaError::RuntimeUnusable { path, .. }), _) => {
                        ResolvedJava::Unusable { path }
                    }
                    (CoreError::Java(JavaError::AutoDetectDisabled { .. }), _) => {
                        ResolvedJava::Unavailable(JavaUnavailable::DetectionDisabled)
                    }
                    (CoreError::Java(JavaError::NoCompatibleRuntime { required_major, .. }), _) => {
                        if settings.auto_download {
                            ResolvedJava::DownloadsAtLaunch {
                                major: required_major,
                            }
                        } else {
                            ResolvedJava::Unavailable(JavaUnavailable::NothingCompatible)
                        }
                    }
                    (error, _) => return Err(error),
                }
            }
        };
        Ok(JavaSelectionState { mode, resolved })
    }

    /// Unmet relations as findings, in their own order.
    fn relation_findings(&self, host: InstalledHost, unmet: Vec<UnmetRequirement>) -> Vec<Finding> {
        // A recorded mod whose jar is gone comes back at the recorded release,
        // when a put-aside copy is kept or the recipe says where to fetch it.
        let layout = self.host_layout(host).ok();
        let restore = |path: &Path| {
            let layout = layout.as_ref()?;
            let put_aside_dir = ephervex_storage::metadata::put_aside_dir(&layout.root);
            let file = layout
                .recipe
                .iter()
                .flat_map(|recipe| &recipe.files)
                .find(|file| file.logical_path == path)?;
            let paths = vec![path.to_path_buf()];
            if crate::verify::kept_copy_restores(&put_aside_dir, file) {
                Some(DiagnosticFix::RestorePutAside(paths))
            } else {
                (!file.downloads.is_empty()).then_some(DiagnosticFix::RestoreFiles(paths))
            }
        };
        unmet
            .into_iter()
            .map(|requirement| match &requirement.dependency {
                // A catalog that says a mod never runs on a server answers
                // "install it?" for the server: no. What asks for it does not
                // belong on a server either, unless the host records the
                // dependency itself, in which case it comes back as recorded.
                UnmetDependency::Missing {
                    recorded: None,
                    server_side: SideSupport::Unsupported,
                    ..
                } if matches!(host, InstalledHost::Server(_)) => {
                    let order = self.disable_order(host, &requirement.requirers);
                    Finding {
                        fix: (!order.is_empty()).then_some(DiagnosticFix::DisableMods(order)),
                        kind: FindingKind::DependentProbablyClientOnly(requirement),
                    }
                }
                UnmetDependency::Disabled(target) => Finding {
                    fix: Some(DiagnosticFix::EnableMods(
                        self.enable_order(host, &target.logical_path),
                    )),
                    kind: FindingKind::DependencyDisabled(requirement),
                },
                UnmetDependency::Missing { recorded, .. } => Finding {
                    fix: recorded.as_deref().and_then(restore),
                    kind: FindingKind::DependencyMissing(requirement),
                },
            })
            .collect()
    }

    /// The crash report of the last run, if it crashed.
    fn recent_crash(&self, host: InstalledHost, findings: &mut Vec<Finding>) -> Option<String> {
        let review = self.crash_review(host).ok().flatten()?;
        let mut suspects: Vec<String> = Vec::new();
        for suspect in review.analysis.stated() {
            let label = suspect.label().to_owned();
            if !suspects.contains(&label) {
                suspects.push(label);
            }
        }
        findings.push(Finding {
            kind: FindingKind::RecentCrash {
                report: review.report_name.clone(),
                failure: review.analysis.failure.clone(),
                suspects,
                client_code_on_server: review.analysis.client_code_on_server,
            },
            fix: None,
        });
        Some(review.report_name)
    }

    /// The last start's log, from its beginning, where loader refusals are.
    fn start_log(&self, host: InstalledHost) -> Option<String> {
        self.read_diagnostic(
            &DiagnosticRequest::new(diagnostic_scope(host), DiagnosticKind::Log, "latest.log")
                .with_anchor(TextAnchor::Head)
                .with_budget(MAX_VIEW_BYTES),
        )
        .ok()
        .map(|view| view.text)
    }

    /// The mod at `path` and every turned-off mod it requires, requirements
    /// first so nothing is turned on before what it needs.
    fn enable_order(&self, host: InstalledHost, path: &Path) -> Vec<PathBuf> {
        let mut order = vec![path.to_path_buf()];
        if let Ok(required) = self.dependencies_of(host, path) {
            let mut disabled = required.disabled;
            disabled.sort_by_key(|entry| entry.distance);
            order.extend(disabled.into_iter().map(|entry| entry.logical_path));
        }
        order.dedup();
        order.reverse();
        order
    }

    /// The loading mods among `requirers` and every loading mod that needs
    /// one of them, dependents first so nothing is turned off while something
    /// that needs it is still on.
    fn disable_order(&self, host: InstalledHost, requirers: &[ImpactedMod]) -> Vec<PathBuf> {
        let mut found: Vec<(u32, PathBuf)> = Vec::new();
        for requirer in requirers {
            if requirer.presence == ModPresence::Installed {
                found.push((0, requirer.logical_path.clone()));
            }
            // A requirer that is already off still has loading mods that need
            // it, directly or through other mods that are off.
            if let Ok(dependents) = self.loading_dependents_of(host, &requirer.logical_path) {
                found.extend(
                    dependents
                        .into_iter()
                        .map(|entry| (entry.distance, entry.logical_path)),
                );
            }
        }
        found.sort_by_key(|(distance, _)| std::cmp::Reverse(*distance));
        let mut order: Vec<PathBuf> = Vec::new();
        for (_, path) in found {
            if !order.contains(&path) {
                order.push(path);
            }
        }
        order
    }

    async fn check_integrity(
        &self,
        host: InstalledHost,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<IntegrityCheck> {
        reporter.set_stage(Some("operation-verifying-host".to_owned()));
        let files = self.verify_host(host, reporter, cancel).await?;
        let shared = match host {
            InstalledHost::Instance(instance) => {
                reporter.set_stage(Some("operation-stage-checking-shared-files".to_owned()));
                Some(
                    self.verify_shared_artifacts(instance)
                        .await
                        .map_err(Box::new),
                )
            }
            InstalledHost::Server(_) => None,
        };
        Ok(IntegrityCheck { files, shared })
    }
}

/// What a Java plan that chose a runtime says about the host. A problem with
/// the runtime itself comes before a customization.
fn selected_java(
    app: &App,
    plan: &JavaPlan,
    use_automatic: Option<DiagnosticFix>,
) -> (JavaCheck, Vec<Finding>) {
    let mut problems = crate::java_advisory::vulnerable_java_findings(
        &plan.runtime,
        &app.host_cpu,
        app.launcher_names_java(&plan.runtime),
    );
    let runtime = JavaRuntimeSummary::of(plan);
    let required_major = plan.required.major;
    let layer = match plan.choice {
        JavaPathChoice::Pinned { source, .. } => Some(JavaLayer::of(source)),
        JavaPathChoice::Automatic => None,
    };
    problems.extend(layer.map(|layer| Finding {
        kind: FindingKind::JavaCustomized {
            layer,
            runtime: runtime.clone(),
            required_major,
        },
        fix: use_automatic,
    }));
    let findings = problems;
    (
        JavaCheck::Selected {
            required_major,
            runtime,
            layer,
        },
        findings,
    )
}

/// What a Java plan that failed says about the host.
fn java_refusal(
    error: CoreError,
    attempted: Option<&JavaRuntime>,
    pinned_layer: Option<JavaLayer>,
    required_major: u32,
    use_automatic: Option<DiagnosticFix>,
    auto_download: bool,
) -> (JavaCheck, Vec<Finding>) {
    let refused = |kind: FindingKind, fix: Option<DiagnosticFix>| {
        (
            JavaCheck::Refused {
                required_major: Some(required_major),
                attempted: attempted.map(JavaRuntimeSummary::of_runtime),
            },
            vec![Finding { kind, fix }],
        )
    };
    match error {
        CoreError::Java(JavaError::PinnedRuntimeIncompatible {
            path,
            pinned_by,
            rejection,
        }) => {
            let layer = JavaLayer::of(pinned_by);
            refused(
                FindingKind::JavaIncompatible {
                    layer,
                    path,
                    required_major,
                    mismatch: JavaMismatch::of(&rejection.reason),
                },
                use_automatic.filter(|_| layer == JavaLayer::Host),
            )
        }
        CoreError::Java(JavaError::RuntimeUnusable { path, .. }) => {
            let layer = pinned_layer.unwrap_or(JavaLayer::Host);
            refused(
                FindingKind::JavaUnusable { layer, path },
                use_automatic.filter(|_| layer == JavaLayer::Host),
            )
        }
        CoreError::Java(JavaError::AutoDetectDisabled { required_major }) => refused(
            FindingKind::JavaUnavailable {
                required_major,
                reason: JavaUnavailable::DetectionDisabled,
            },
            None,
        ),
        CoreError::Java(JavaError::NoCompatibleRuntime { required_major, .. }) if auto_download => {
            (JavaCheck::DownloadsAtLaunch { required_major }, Vec::new())
        }
        CoreError::Java(JavaError::NoCompatibleRuntime { required_major, .. }) => refused(
            FindingKind::JavaUnavailable {
                required_major,
                reason: JavaUnavailable::NothingCompatible,
            },
            None,
        ),
        error => (JavaCheck::Failed(Box::new(error)), Vec::new()),
    }
}

/// A server without valid Minecraft EULA consent, which no start gets past.
fn eula_finding(app: &App, host: InstalledHost) -> Option<Finding> {
    let InstalledHost::Server(_) = host else {
        return None;
    };
    let malformed = match app.server_eula_status() {
        EulaStatus::Accepted { .. } => return None,
        EulaStatus::NotAccepted => false,
        EulaStatus::Malformed => true,
    };
    Some(Finding {
        kind: FindingKind::EulaNotAccepted { malformed },
        fix: None,
    })
}

/// Jars in `mods/` that nothing recorded, as one customization.
fn hand_placed_finding(snapshot: &crate::mods::ManagedModSnapshot) -> Option<Finding> {
    let names: Vec<String> = snapshot
        .mods
        .iter()
        .filter(|entry| {
            entry.origin == ephervex_model::ModOrigin::HandPlaced
                && entry.presence == ModPresence::Installed
        })
        .map(|entry| entry.file_name.clone())
        .collect();
    (!names.is_empty()).then_some(Finding {
        kind: FindingKind::HandPlacedMods { names },
        fix: None,
    })
}

fn integrity_findings(check: &IntegrityCheck) -> Vec<Finding> {
    let mut findings = Vec::new();
    let listed = |files: Vec<&crate::verify::VerifiedFile>| -> Vec<(PathBuf, Integrity)> {
        files
            .into_iter()
            .map(|file| (file.logical_path.clone(), file.integrity.clone()))
            .collect()
    };
    let repairable = listed(check.files.repairable().collect());
    let unrepairable = listed(check.files.unrepairable().collect());
    if !repairable.is_empty() || !unrepairable.is_empty() {
        findings.push(Finding {
            fix: (!repairable.is_empty()).then(|| {
                DiagnosticFix::RestoreFiles(
                    repairable.iter().map(|(path, _)| path.clone()).collect(),
                )
            }),
            kind: FindingKind::ManagedFilesDamaged {
                repairable,
                unrepairable,
            },
        });
    }
    let put_aside: Vec<PathBuf> = check
        .files
        .put_aside()
        .map(|file| file.logical_path.clone())
        .collect();
    if !put_aside.is_empty() {
        findings.push(Finding {
            fix: Some(DiagnosticFix::RestorePutAside(put_aside.clone())),
            kind: FindingKind::ModsPutAside { files: put_aside },
        });
    }
    if let Some(Ok(shared)) = &check.shared {
        let files: Vec<DamagedSharedFile> = shared
            .faults()
            .map(|file| DamagedSharedFile {
                name: file.logical_path.clone(),
                stored_at: shared.location_of(file).map(Path::to_path_buf),
            })
            .collect();
        if !files.is_empty() {
            findings.push(Finding {
                kind: FindingKind::SharedFilesDamaged { files },
                fix: None,
            });
        }
    }
    findings
}

fn jvm_findings(app: &App, host_override: Option<&ephervex_model::JvmSettings>) -> Vec<Finding> {
    let mut findings = Vec::new();
    let host_args = host_override.map_or(0, |settings| settings.jvm_args.len());
    let launcher_args = app.java_settings().jvm_args.len();
    if host_args > 0 {
        findings.push(Finding {
            kind: FindingKind::JvmArgumentsCustomized {
                layer: JavaLayer::Host,
                count: host_args,
            },
            fix: None,
        });
    } else if launcher_args > 0 {
        findings.push(Finding {
            kind: FindingKind::JvmArgumentsCustomized {
                layer: JavaLayer::Launcher,
                count: launcher_args,
            },
            fix: None,
        });
    }
    if let Some(settings) = host_override
        && (settings.min_memory_mib.is_some() || settings.max_memory_mib.is_some())
    {
        findings.push(Finding {
            kind: FindingKind::MemoryCustomized {
                min_mib: settings.min_memory_mib,
                max_mib: settings.max_memory_mib,
            },
            fix: None,
        });
    }
    findings
}

/// Whether two paths name the same file once links are resolved.
fn same_file(left: &Path, right: &Path) -> bool {
    matches!(
        (std::fs::canonicalize(left), std::fs::canonicalize(right)),
        (Ok(left), Ok(right)) if left == right
    )
}

pub(crate) const fn java_target(host: InstalledHost) -> JavaTarget {
    match host {
        InstalledHost::Instance(id) => JavaTarget::Client(id),
        InstalledHost::Server(id) => JavaTarget::Server(id),
    }
}

const fn diagnostic_scope(host: InstalledHost) -> DiagnosticScope {
    match host {
        InstalledHost::Instance(id) => DiagnosticScope::Client(id),
        InstalledHost::Server(id) => DiagnosticScope::Server(id),
    }
}

impl HostDiagnosis {
    /// A plain-text summary to paste into a bug report or support thread.
    ///
    /// Paths under the user's home directory are written from `~`, and JVM
    /// argument values are left out, since either can carry something private.
    #[must_use]
    pub fn technical_report(&self) -> String {
        self.technical_report_with_home(std::env::home_dir().as_deref())
    }

    pub(crate) fn technical_report_with_home(&self, home: Option<&Path>) -> String {
        use std::fmt::Write as _;

        let path = |path: &Path| redact_home(path, home);
        let mut out = String::from("Ephervex diagnostic report\n\n");
        let _ = writeln!(out, "Ephervex: {}", ephervex_model::APP_VERSION);
        let _ = writeln!(out, "Host: {}", self.host.kind());
        let _ = writeln!(out, "Minecraft: {}", self.minecraft_version);
        let _ = writeln!(out, "Loader: {}", self.loader);
        write_java(&mut out, &self.java, &path, home);
        let problems = self.problems().count();
        let customizations = self.customizations().count();
        let _ = writeln!(
            out,
            "Result: {}",
            if problems == 0 {
                "no problems found".to_owned()
            } else {
                format!("{problems} problem(s), {customizations} customization(s)")
            }
        );

        for (title, class) in [
            ("Problems", FindingClass::Problem),
            ("Valid, customized", FindingClass::Customized),
        ] {
            let lines: Vec<String> = self
                .findings
                .iter()
                .filter(|finding| finding.class() == class)
                .map(|finding| report_line(&finding.kind, &path))
                .collect();
            if lines.is_empty() {
                continue;
            }
            let _ = write!(out, "\n{title}:\n");
            for line in lines {
                let _ = writeln!(out, "- {line}");
            }
        }

        let _ = write!(
            out,
            "\nMods: {} enabled, {} turned off; requirements recorded for {}, unknown for {}; {} required project(s) could not be confirmed missing\n",
            self.mods.enabled,
            self.mods.disabled,
            self.mods.answered,
            self.mods.unanswered,
            self.mods.unconfirmed
        );
        out.push_str("\nIntegrity:\n");
        write_integrity(&mut out, self.integrity.as_ref(), home);
        out.push_str("\nRecent run:\n");
        match &self.recent_crash {
            Some(report) => {
                let _ = writeln!(
                    out,
                    "- Crashed after its last start; crash report: {report}"
                );
            }
            None => out.push_str("- No crash report since its last start\n"),
        }
        if !self.loader_log_read {
            out.push_str("- latest.log could not be read\n");
        }
        out
    }
}

fn write_java(
    out: &mut String,
    java: &JavaCheck,
    path: &dyn Fn(&Path) -> String,
    home: Option<&Path>,
) {
    use std::fmt::Write as _;

    match java {
        JavaCheck::Selected {
            required_major,
            runtime,
            layer,
        } => {
            let _ = writeln!(*out, "Java required: {required_major}");
            let source = match (layer, runtime.managed) {
                (Some(JavaLayer::Host), _) => "host override",
                (Some(JavaLayer::Launcher), _) => "launcher preference",
                (None, true) => "automatic, managed",
                (None, false) => "automatic",
            };
            let _ = writeln!(
                *out,
                "Java selected: {} [{source}] {}",
                runtime_line(runtime),
                path(&runtime.path)
            );
        }
        JavaCheck::DownloadsAtLaunch { required_major } => {
            let _ = writeln!(*out, "Java required: {required_major}");
            let _ = writeln!(
                *out,
                "Java selected: managed Java {required_major}, downloaded at launch"
            );
        }
        JavaCheck::Refused {
            required_major,
            attempted,
        } => {
            if let Some(major) = required_major {
                let _ = writeln!(*out, "Java required: {major}");
            }
            out.push_str("Java selected: none usable\n");
            if let Some(runtime) = attempted {
                let _ = writeln!(
                    *out,
                    "Java refused: {} {}",
                    runtime_line(runtime),
                    path(&runtime.path)
                );
            }
        }
        JavaCheck::Failed(error) => {
            let _ = writeln!(
                *out,
                "Java: not checked ({})",
                redact_text(&error.to_string(), home)
            );
        }
    }
}

/// A runtime's version, vendor and architecture, as the report prints them.
fn runtime_line(runtime: &JavaRuntimeSummary) -> String {
    format!("{} ({}, {})", runtime.version, runtime.vendor, runtime.arch)
}

fn write_integrity(out: &mut String, integrity: Option<&IntegrityCheck>, home: Option<&Path>) {
    use std::fmt::Write as _;

    match integrity {
        None => out.push_str("- Recorded files not checked\n"),
        Some(check) => {
            let files = &check.files;
            let _ = writeln!(
                *out,
                "- {} recorded files: {} intact, {} put aside, {} missing, {} damaged, {} unreadable, {} without a checksum",
                files.files.len(),
                files.count(&Integrity::Intact),
                files.count(&Integrity::PutAside),
                files.count(&Integrity::Absent),
                files.count(&Integrity::Corrupt),
                files.count(&Integrity::Unreadable),
                files.count(&Integrity::Unverifiable),
            );
            match &check.shared {
                None => {}
                Some(Ok(shared)) if !shared.metadata_cached => {
                    out.push_str("- Shared launch files: not checked, release not launched yet\n");
                }
                Some(Ok(shared)) => {
                    let waiting = shared.not_yet_fetched().count();
                    let _ = writeln!(
                        *out,
                        "- Shared launch files: {} checked, {} damaged, {} not downloaded yet",
                        shared.files.len() - waiting,
                        shared.faults().count(),
                        waiting
                    );
                }
                Some(Err(error)) if error.is_damaged_local_data() => {
                    let _ = writeln!(
                        *out,
                        "- Shared launch files: damaged ({})",
                        redact_text(&error.to_string(), home)
                    );
                }
                Some(Err(error)) => {
                    let _ = writeln!(
                        *out,
                        "- Shared launch files: not checked ({})",
                        redact_text(&error.to_string(), home)
                    );
                }
            }
        }
    }
}

/// The report line for mods whose requirement a server cannot run.
fn client_only_dependent_line(requirement: &UnmetRequirement) -> String {
    let UnmetDependency::Missing { name, .. } = &requirement.dependency else {
        return String::new();
    };
    let dependents: Vec<&str> = requirement
        .requirers
        .iter()
        .map(|requirer| requirer.name.as_str())
        .collect();
    format!(
        "{name} does not run on a server; mods that require it are most likely client-only: {}",
        dependents.join(", ")
    )
}

/// The report line for shared launch files whose bytes are wrong, with where
/// each is stored.
fn shared_files_line(files: &[DamagedSharedFile], path: &dyn Fn(&Path) -> String) -> String {
    format!(
        "Shared launch files damaged: {}",
        files
            .iter()
            .map(|file| match &file.stored_at {
                Some(stored_at) => format!("{} at {}", file.name.display(), path(stored_at)),
                None => file.name.display().to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// The report line for a runtime a known advisory affects, with what happens
/// to it or what to do.
fn vulnerable_java_line(
    runtime: &JavaRuntimeSummary,
    advisory: &AdvisoryMatch,
    replaced_at_launch: bool,
    path: &dyn Fn(&Path) -> String,
) -> String {
    let vendor = if runtime.vendor.trim().is_empty() {
        "vendor unknown"
    } else {
        runtime.vendor.as_str()
    };
    let mut line = format!(
        "Java {} ({vendor}) at {} is affected by {advisory}",
        runtime.version,
        path(&runtime.path)
    );
    if replaced_at_launch {
        line.push_str("; the next launch replaces it with the current build");
    } else if !advisory.advisory.mitigation.is_empty() {
        line.push_str("; mitigation: ");
        line.push_str(&advisory.advisory.mitigation.join(" "));
    }
    line
}

fn report_line(kind: &FindingKind, path: &dyn Fn(&Path) -> String) -> String {
    use std::fmt::Write as _;

    let chain = |requirement: &UnmetRequirement| {
        requirement
            .chain
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>()
            .join(" -> ")
    };
    match kind {
        FindingKind::EulaNotAccepted { malformed: false } => {
            "Minecraft EULA consent not accepted; server starts are refused".to_owned()
        }
        FindingKind::EulaNotAccepted { malformed: true } => {
            "Recorded Minecraft EULA consent is invalid; server starts are refused".to_owned()
        }
        FindingKind::RecentCrash {
            report,
            failure,
            suspects,
            client_code_on_server,
        } => {
            let mut line = format!(
                "Crashed: {} ({report})",
                failure.as_deref().unwrap_or("no failure stated")
            );
            if !suspects.is_empty() {
                let _ = write!(line, "; named: {}", suspects.join(", "));
            }
            if *client_code_on_server {
                line.push_str("; client-only code ran on a server");
            }
            line
        }
        FindingKind::LoaderReportedDependency(reported) => format!(
            "Loader refused to start without {} {}, found {}",
            reported.mod_id,
            reported.versions_asked_for(),
            reported.actual.as_deref().unwrap_or("nothing")
        ),
        FindingKind::JavaIncompatible { .. }
        | FindingKind::JavaUnusable { .. }
        | FindingKind::JavaUnavailable { .. } => java_problem_line(kind, path),
        FindingKind::JavaVulnerable {
            runtime,
            advisory,
            replaced_at_launch,
        } => vulnerable_java_line(runtime, advisory, *replaced_at_launch, path),
        FindingKind::DependencyDisabled(requirement) => {
            let UnmetDependency::Disabled(disabled) = &requirement.dependency else {
                return String::new();
            };
            format!(
                "{} is turned off; required by {}",
                disabled.name,
                chain(requirement)
            )
        }
        FindingKind::DependencyMissing(requirement) => {
            let UnmetDependency::Missing { name, .. } = &requirement.dependency else {
                return String::new();
            };
            format!(
                "{name} is not installed; required by {}",
                chain(requirement)
            )
        }
        FindingKind::DependentProbablyClientOnly(requirement) => {
            client_only_dependent_line(requirement)
        }
        FindingKind::DeclaredConflict(conflict) => format!(
            "{} declares it does not work with {}",
            conflict.declared_by.name, conflict.conflicts_with.name
        ),
        FindingKind::ManagedFilesDamaged {
            repairable,
            unrepairable,
        } => {
            let names: Vec<String> = repairable
                .iter()
                .chain(unrepairable)
                .map(|(file, integrity)| format!("{} ({})", file.display(), integrity.as_str()))
                .collect();
            format!(
                "Recorded files missing or damaged ({} can be restored): {}",
                repairable.len(),
                names.join(", ")
            )
        }
        FindingKind::SharedFilesDamaged { files } => shared_files_line(files, path),
        FindingKind::JavaCustomized { .. }
        | FindingKind::JvmArgumentsCustomized { .. }
        | FindingKind::MemoryCustomized { .. }
        | FindingKind::HandPlacedMods { .. }
        | FindingKind::ModsPutAside { .. } => customization_line(kind, path),
    }
}

fn customization_line(kind: &FindingKind, path: &dyn Fn(&Path) -> String) -> String {
    match kind {
        FindingKind::JavaCustomized {
            layer: pinned,
            runtime,
            ..
        } => format!(
            "Java {} ({}): {}",
            runtime.version,
            layer_label(*pinned),
            path(&runtime.path)
        ),
        FindingKind::JvmArgumentsCustomized {
            layer: pinned,
            count,
        } => format!(
            "{count} JVM argument(s) ({}); values omitted",
            layer_label(*pinned)
        ),
        FindingKind::MemoryCustomized { min_mib, max_mib } => format!(
            "Memory override: min {}, max {}",
            min_mib.map_or_else(|| "default".to_owned(), |mib| format!("{mib} MiB")),
            max_mib.map_or_else(|| "default".to_owned(), |mib| format!("{mib} MiB"))
        ),
        FindingKind::HandPlacedMods { names } => {
            format!("Hand-placed mods: {}", names.join(", "))
        }
        FindingKind::ModsPutAside { files } => format!(
            "Mods put aside, each can be restored: {}",
            files
                .iter()
                .map(|file| file.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => String::new(),
    }
}

fn java_problem_line(kind: &FindingKind, path: &dyn Fn(&Path) -> String) -> String {
    match kind {
        FindingKind::JavaIncompatible {
            layer: pinned,
            path: runtime,
            mismatch,
            ..
        } => format!(
            "Incompatible Java ({}): {}, {mismatch}",
            layer_label(*pinned),
            path(runtime)
        ),
        FindingKind::JavaUnusable {
            layer: pinned,
            path: runtime,
        } => format!(
            "Java path ({}) is not a usable runtime: {}",
            layer_label(*pinned),
            path(runtime)
        ),
        FindingKind::JavaUnavailable {
            required_major,
            reason,
        } => match reason {
            JavaUnavailable::DetectionDisabled => {
                format!("No Java {required_major}: detection is off and no path is set")
            }
            JavaUnavailable::NothingCompatible => {
                format!("No Java {required_major} installed, and automatic download is off")
            }
        },
        _ => String::new(),
    }
}

const fn layer_label(layer: JavaLayer) -> &'static str {
    match layer {
        JavaLayer::Host => "host override",
        JavaLayer::Launcher => "launcher preference",
    }
}

/// Free text with the home directory written as `~`.
fn redact_text(text: &str, home: Option<&Path>) -> String {
    match home.map(|home| home.display().to_string()) {
        Some(home) if !home.is_empty() && home != "/" => text.replace(&home, "~"),
        _ => text.to_owned(),
    }
}

/// A path as the report prints it, from `~` when it is under `home`.
fn redact_home(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::panic)]
    use super::*;

    fn reported(requested_by: &str, range: &str) -> LoaderReportedDependency {
        LoaderReportedDependency {
            mod_id: "libx".to_owned(),
            requested_by: requested_by.to_owned(),
            expected_range: range.to_owned(),
            actual: None,
        }
    }

    #[test]
    fn host_facts_are_the_committed_selection_while_the_index_row_lags() {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app");
        let client = app
            .create_client_for_test(ephervex_storage::NewClient::new(
                "lagging",
                "1.21.1",
                ephervex_model::LoaderSelection::exact(
                    ephervex_model::LoaderKind::NeoForge,
                    "21.1.100",
                ),
            ))
            .expect("client");
        let committed = app
            .commit_client_without_index_for_test(client.id, |committed| {
                committed.loader = ephervex_model::LoaderSelection::exact(
                    ephervex_model::LoaderKind::NeoForge,
                    "21.1.172",
                );
                committed.java_override =
                    Some(ephervex_model::JavaOverride::new("/opt/jdk/bin/java"));
            })
            .expect("commit");

        let facts = app
            .host_facts(InstalledHost::Instance(client.id))
            .expect("facts");

        assert_eq!(facts.loader, committed.loader);
        assert_eq!(
            facts.java_override,
            Some(std::path::PathBuf::from("/opt/jdk/bin/java"))
        );
    }

    #[test]
    fn ranges_that_cannot_be_narrowed_are_each_shown_with_who_asked_once() {
        let grouped = LoaderReportedRequirement::grouped(vec![
            reported("datatrader", "[1.0-beta,)"),
            reported("utilitix", "[1.2,)"),
            reported("skyguis", "[1.0-beta,)"),
            reported("skyguis", "[1.0-beta,)"),
        ]);
        assert_eq!(grouped.len(), 1, "{grouped:?}");
        let requirement = &grouped[0];
        assert_eq!(requirement.accepted_range, None);
        assert_eq!(
            requirement.ranges_asked_for(),
            [
                (
                    "[1.0-beta,)".to_owned(),
                    vec!["datatrader".to_owned(), "skyguis".to_owned()]
                ),
                ("[1.2,)".to_owned(), vec!["utilitix".to_owned()]),
            ]
        );
    }

    #[test]
    fn report_paths_under_home_start_from_a_tilde() {
        let home = Path::new("/home/someone");
        assert_eq!(
            redact_home(Path::new("/home/someone/.jdks/21/bin/java"), Some(home)),
            "~/.jdks/21/bin/java"
        );
        assert_eq!(
            redact_home(Path::new("/usr/lib/jvm/java-21/bin/java"), Some(home)),
            "/usr/lib/jvm/java-21/bin/java"
        );
        assert_eq!(
            redact_home(Path::new("/home/someone-else/java"), Some(home)),
            "/home/someone-else/java",
            "a sibling that shares the prefix is not under home"
        );
    }

    fn shared_file(name: &str, integrity: crate::verify::Integrity) -> crate::verify::VerifiedFile {
        crate::verify::VerifiedFile {
            logical_path: PathBuf::from(name),
            integrity,
            has_source: true,
        }
    }

    #[allow(clippy::expect_used)]
    fn shared_line(shared: Result<crate::verify::SharedArtifactReport, Box<CoreError>>) -> String {
        let mut out = String::new();
        write_integrity(
            &mut out,
            Some(&IntegrityCheck {
                files: crate::verify::VerificationReport { files: Vec::new() },
                shared: Some(shared),
            }),
            None,
        );
        out.lines()
            .find(|line| line.starts_with("- Shared launch files"))
            .expect("the shared launch files line")
            .to_owned()
    }

    #[test]
    fn the_report_does_not_count_shared_files_that_are_not_downloaded_as_checked() {
        use crate::verify::{Integrity, SharedArtifactReport};

        let line = shared_line(Ok(SharedArtifactReport {
            metadata_cached: true,
            files: vec![
                shared_file("client.jar", Integrity::Intact),
                shared_file("a.jar", Integrity::Absent),
                shared_file("b.jar", Integrity::Absent),
            ],
            loader_libraries_uncovered: false,
            ..SharedArtifactReport::default()
        }));

        assert_eq!(
            line,
            "- Shared launch files: 1 checked, 0 damaged, 2 not downloaded yet"
        );
    }

    #[test]
    fn a_damaged_shared_file_finding_names_where_the_file_is_stored() {
        use crate::verify::{Integrity, SharedArtifactReport};

        let stored_at = PathBuf::from("/cache/libraries/org/example/lib/1.0/lib-1.0.jar");
        let report = SharedArtifactReport {
            metadata_cached: true,
            files: vec![
                shared_file("org.example:lib:1.0", Integrity::Corrupt),
                shared_file("org.example:fine:1.0", Integrity::Intact),
            ],
            locations: [(PathBuf::from("org.example:lib:1.0"), stored_at.clone())].into(),
            loader_libraries_uncovered: false,
        };
        let findings = integrity_findings(&IntegrityCheck {
            files: crate::verify::VerificationReport { files: Vec::new() },
            shared: Some(Ok(report)),
        });

        assert_eq!(findings.len(), 1, "{findings:?}");
        let finding = &findings[0];
        assert_eq!(
            finding.kind,
            FindingKind::SharedFilesDamaged {
                files: vec![DamagedSharedFile {
                    name: PathBuf::from("org.example:lib:1.0"),
                    stored_at: Some(stored_at),
                }]
            }
        );
        assert_eq!(
            report_line(&finding.kind, &|path| path.display().to_string()),
            "Shared launch files damaged: org.example:lib:1.0 at /cache/libraries/org/example/lib/1.0/lib-1.0.jar"
        );
    }

    #[test]
    fn the_report_calls_a_damaged_cached_version_document_damaged_not_unchecked() {
        let damaged = CoreError::from(
            ephervex_minecraft::MinecraftError::CachedVersionMetadataDamaged {
                id: "1.21.1".to_owned(),
            },
        );

        let line = shared_line(Err(Box::new(damaged)));

        assert!(
            line.starts_with("- Shared launch files: damaged ("),
            "{line}"
        );
    }

    const IRIS: &str = "YL57xq9U";

    /// A host whose recipe declares each mod and the projects it requires.
    /// Every mod is its own project, named by its file name.
    fn host_with_mods(
        app: &App,
        on_server: bool,
        declared: &[(&str, &[&str])],
    ) -> (InstalledHost, PathBuf) {
        use ephervex_model::{Hash, HashAlgorithm, ModOrigin};
        use ephervex_pack::{
            PackFileRecipe, PackRecipe, ProviderFileIdentity, SideRequirement, SourceStore,
        };

        let loader = ephervex_model::LoaderSelection::vanilla();
        let (host, root) = if on_server {
            let record = app
                .registry_for_services()
                .create_server(ephervex_storage::NewServer::new(
                    "Client-only dependent",
                    "1.21.1",
                    loader.clone(),
                ))
                .expect("server");
            (InstalledHost::Server(record.id), record.root)
        } else {
            let record = app
                .create_client_for_test(ephervex_storage::NewClient::new(
                    "Client-only dependent",
                    "1.21.1",
                    loader.clone(),
                ))
                .expect("client");
            (InstalledHost::Instance(record.id), record.root)
        };
        let mut recipe = PackRecipe::for_manual_instance("Client-only dependent", "1.21.1", loader);
        recipe.files = declared
            .iter()
            .map(|&(name, requires)| PackFileRecipe {
                logical_path: PathBuf::from("mods").join(format!("{name}.jar")),
                hashes: vec![
                    Hash::new(
                        HashAlgorithm::Sha1,
                        "da39a3ee5e6b4b0d3255bfef95601890afd80709",
                    )
                    .expect("sha1"),
                ],
                downloads: Vec::new(),
                size: Some(0),
                client: SideRequirement::Required,
                server: SideRequirement::Required,
                selected: None,
                origin: ModOrigin::UserSelected,
                identity: Some(ProviderFileIdentity {
                    provider: Some(ephervex_model::ModProvider::Modrinth),
                    project_id: Some(name.to_owned()),
                    version_id: Some(format!("{name}-1")),
                    file_id: None,
                }),
                original_identity: None,
                installed_despite_unsupported: None,
                relations: Some(
                    requires
                        .iter()
                        .map(|project| ephervex_pack::RecipeRelation {
                            kind: ephervex_model::ModRelationKind::Required,
                            target: ephervex_pack::RelationTarget::Project {
                                project_id: (*project).to_owned(),
                                version_id: None,
                            },
                        })
                        .collect(),
                ),
            })
            .collect();
        SourceStore::new(ephervex_storage::metadata::source_dir(&root))
            .write_recipe(&recipe)
            .expect("recipe");
        let game = match host {
            InstalledHost::Server(_) => ephervex_storage::metadata::server_game_dir(&root),
            InstalledHost::Instance(_) => ephervex_storage::metadata::client_game_dir(&root),
        };
        std::fs::create_dir_all(game.join("mods")).expect("mods");
        for (name, _) in declared {
            std::fs::write(game.join("mods").join(format!("{name}.jar")), b"").expect("jar");
        }
        (host, game.join("mods"))
    }

    /// What the catalog check leaves behind once it has named the dependency's
    /// server side.
    fn unmet_with_server_side(
        app: &App,
        host: InstalledHost,
        server_side: SideSupport,
    ) -> Vec<UnmetRequirement> {
        let mut unmet = app.requirement_problems(host).expect("problems").unmet;
        for requirement in &mut unmet {
            if let UnmetDependency::Missing {
                server_side: side, ..
            } = &mut requirement.dependency
            {
                *side = server_side;
            }
        }
        unmet
    }

    #[tokio::test]
    async fn a_servers_dependency_that_never_runs_on_a_server_makes_what_requires_it_client_only() {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app");
        let (host, mods) = host_with_mods(
            &app,
            true,
            &[
                ("iris-search", &[IRIS]),
                ("search-addon", &["iris-search"]),
                ("create", &[]),
            ],
        );

        let findings = app.relation_findings(
            host,
            unmet_with_server_side(&app, host, SideSupport::Unsupported),
        );

        let [finding] = findings.as_slice() else {
            panic!("{findings:?}");
        };
        assert!(matches!(
            finding.kind,
            FindingKind::DependentProbablyClientOnly(_)
        ));
        assert_eq!(finding.class(), FindingClass::Problem);
        assert_eq!(
            finding.fix,
            Some(DiagnosticFix::DisableMods(vec![
                PathBuf::from("mods/search-addon.jar"),
                PathBuf::from("mods/iris-search.jar"),
            ])),
            "what needs the dependent goes too, first, so it is not left needing a turned-off mod"
        );
        let fix = finding.fix.clone().expect("fix");
        assert!(fix.touches_mods(), "an isolation session owns the mods");

        let preview = app.preview_fix(host, &fix).await.expect("preview");
        assert_eq!(
            preview.changes,
            [
                ProposedChange::Disable {
                    name: "search-addon.jar".to_owned(),
                    logical_path: PathBuf::from("mods/search-addon.jar"),
                },
                ProposedChange::Disable {
                    name: "iris-search.jar".to_owned(),
                    logical_path: PathBuf::from("mods/iris-search.jar"),
                },
            ]
        );
        assert!(
            mods.join("iris-search.jar").is_file(),
            "a preview changes nothing"
        );

        let outcome = app
            .apply_fix(
                host,
                &fix,
                &OperationReporter::silent("fixing"),
                &CancellationToken::new(),
            )
            .await
            .expect("apply");
        assert_eq!(outcome.applied, ["search-addon.jar", "iris-search.jar"]);
        assert!(mods.join("iris-search.jar.disabled").is_file());
        assert!(mods.join("search-addon.jar.disabled").is_file());
        assert!(mods.join("create.jar").is_file(), "unrelated mods stay on");
        assert!(
            app.requirement_problems(host)
                .expect("problems")
                .unmet
                .is_empty()
        );
    }

    #[test]
    fn every_mod_that_requires_a_server_unsupported_dependency_is_turned_off_with_it() {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app");
        let (host, _mods) = host_with_mods(
            &app,
            true,
            &[("iris-search", &[IRIS]), ("iris-tweaks", &[IRIS])],
        );

        let findings = app.relation_findings(
            host,
            unmet_with_server_side(&app, host, SideSupport::Unsupported),
        );

        let [finding] = findings.as_slice() else {
            panic!("{findings:?}");
        };
        assert_eq!(
            finding.fix,
            Some(DiagnosticFix::DisableMods(vec![
                PathBuf::from("mods/iris-search.jar"),
                PathBuf::from("mods/iris-tweaks.jar"),
            ]))
        );
    }

    #[test]
    fn a_server_is_never_offered_a_client_only_dependency_whose_requirer_is_turned_off() {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app");
        let (host, mods) = host_with_mods(
            &app,
            true,
            &[("iris-search", &[IRIS]), ("search-addon", &["iris-search"])],
        );
        std::fs::rename(
            mods.join("iris-search.jar"),
            mods.join("iris-search.jar.disabled"),
        )
        .expect("turn off");

        let findings = app.relation_findings(
            host,
            unmet_with_server_side(&app, host, SideSupport::Unsupported)
                .into_iter()
                .filter(|requirement| {
                    matches!(
                        requirement.dependency,
                        UnmetDependency::Missing { recorded: None, .. }
                    )
                })
                .collect(),
        );

        let [finding] = findings.as_slice() else {
            panic!("{findings:?}");
        };
        assert!(matches!(
            finding.kind,
            FindingKind::DependentProbablyClientOnly(_)
        ));
        assert_eq!(
            finding.fix,
            Some(DiagnosticFix::DisableMods(vec![PathBuf::from(
                "mods/search-addon.jar"
            )])),
            "the loading mod that needs the turned-off requirer is what goes"
        );
    }

    #[test]
    fn a_loading_mod_that_needs_a_turned_off_requirer_through_other_turned_off_mods_is_turned_off()
    {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app");
        let (host, mods) = host_with_mods(
            &app,
            true,
            &[
                ("iris-search", &[IRIS]),
                ("search-lib", &["iris-search"]),
                ("search-addon", &["search-lib"]),
            ],
        );
        for name in ["iris-search", "search-lib"] {
            std::fs::rename(
                mods.join(format!("{name}.jar")),
                mods.join(format!("{name}.jar.disabled")),
            )
            .expect("turn off");
        }

        let findings = app.relation_findings(
            host,
            unmet_with_server_side(&app, host, SideSupport::Unsupported)
                .into_iter()
                .filter(|requirement| {
                    matches!(
                        requirement.dependency,
                        UnmetDependency::Missing { recorded: None, .. }
                    )
                })
                .collect(),
        );

        let [finding] = findings.as_slice() else {
            panic!("{findings:?}");
        };
        assert_eq!(
            finding.fix,
            Some(DiagnosticFix::DisableMods(vec![PathBuf::from(
                "mods/search-addon.jar"
            )]))
        );
    }

    #[test]
    fn a_dependency_whose_server_side_is_not_declared_unsupported_keeps_the_missing_finding() {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app");
        let (host, _mods) = host_with_mods(&app, true, &[("iris-search", &[IRIS])]);

        for side in [
            SideSupport::Unknown,
            SideSupport::Required,
            SideSupport::Optional,
        ] {
            let findings = app.relation_findings(host, unmet_with_server_side(&app, host, side));
            assert!(
                matches!(
                    findings.as_slice(),
                    [Finding {
                        kind: FindingKind::DependencyMissing(_),
                        fix: None
                    }]
                ),
                "{side:?}: {findings:?}"
            );
        }
    }

    #[test]
    fn a_client_still_needs_a_dependency_that_only_runs_on_a_client() {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app");
        let (host, _mods) = host_with_mods(&app, false, &[("iris-search", &[IRIS])]);

        let findings = app.relation_findings(
            host,
            unmet_with_server_side(&app, host, SideSupport::Unsupported),
        );

        assert!(
            matches!(
                findings.as_slice(),
                [Finding {
                    kind: FindingKind::DependencyMissing(_),
                    fix: None
                }]
            ),
            "{findings:?}"
        );
    }

    #[tokio::test]
    async fn a_canceled_disable_lists_the_mods_it_never_reached() {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app");
        let (host, mods) = host_with_mods(&app, true, &[("iris-search", &[IRIS])]);
        let cancel = CancellationToken::new();
        cancel.cancel();

        let outcome = app
            .apply_fix(
                host,
                &DiagnosticFix::DisableMods(vec![PathBuf::from("mods/iris-search.jar")]),
                &OperationReporter::silent("fixing"),
                &cancel,
            )
            .await
            .expect("apply");

        assert!(outcome.was_canceled());
        assert_eq!(outcome.skipped, ["iris-search.jar"]);
        assert!(outcome.applied.is_empty());
        assert!(mods.join("iris-search.jar").is_file());
    }
}
