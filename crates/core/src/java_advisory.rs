//! Runtimes a known security advisory affects, and replacing a managed one
//! with the current build of its release.
//!
//! A runtime Ephervex manages is replaced by the current Temurin build of the
//! same major, never another major. The new build is installed and probed
//! before anything else changes; the hosts and the launcher preference that
//! named the old build are moved to it, and the old build is removed only once
//! nothing names it and no process runs from it.
//!
//! A launch that would run a flagged managed runtime whose release has a fix
//! replaces it first, while it holds the host. When that cannot be done, the
//! launch goes ahead on the old build and the warning stays. A build the
//! launcher preference names is left to the user, because a launch does not
//! change launcher settings (ADR 0061). A runtime found on the system is only
//! ever reported: it belongs to whoever installed it.

use std::path::Path;
use std::sync::Arc;

use ephervex_java::{
    AdvisoryMatch, HostCpu, JavaError, JavaRuntime, JavaSourceKind, advisories_affecting,
};
use ephervex_model::JavaOverride;
use tracing::{debug, info, instrument, warn};

use crate::app::{App, JavaPlanRequest};
use crate::diagnosis::{Finding, FindingKind, JavaRuntimeSummary};
use crate::error::{CoreError, CoreResult};
use crate::java_choices::PinningHost;
use crate::mods::InstalledHost;
use crate::{CancellationToken, ManagedInstallation, OperationReporter};

/// What replacing a managed runtime did.
#[derive(Debug)]
pub struct ManagedJavaReplacement {
    /// The build that was replaced, as it was probed before the replacement.
    pub previous: JavaRuntime,
    /// The current build of the same major, installed and verified.
    pub installation: ManagedInstallation,
    /// Hosts whose own Java setting now names the new build.
    pub moved: Vec<PinningHost>,
    /// Whether the launcher preference now names the new build.
    pub moved_launcher: bool,
    /// Why the previous build is still installed, `None` when it was removed.
    pub kept: Option<PreviousBuildKept>,
    /// The advisories that still affect the new build on this machine.
    pub advisories: Vec<AdvisoryMatch>,
}

/// Why a replacement left the previous build installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviousBuildKept {
    /// No newer build of the release is available, so nothing changed.
    NoNewerBuild,
    /// These settings still name it and could not be moved: hosts that are
    /// running or busy, and the launcher preference.
    StillNamed {
        hosts: Vec<PinningHost>,
        launcher: bool,
    },
    /// A process, such as a running game or server, runs from it.
    InUse,
}

/// A newer build installed beside the one it replaces.
struct StagedReplacement {
    previous: JavaRuntime,
    installation: ManagedInstallation,
}

/// The settings that named the previous build, sorted by what happened.
#[derive(Default)]
struct MovedPins {
    moved: Vec<PinningHost>,
    blocked: Vec<PinningHost>,
    launcher: bool,
}

/// The host a launch holds, whose own Java setting is written through the
/// launch rather than claimed again.
pub(crate) struct LaunchingHost<'a> {
    pub(crate) host: InstalledHost,
    pub(crate) set_java: &'a mut dyn FnMut(&JavaOverride) -> CoreResult<()>,
}

/// One problem per advisory that affects the runtime a host would run with,
/// when it runs on `cpu`. `launcher_names_it` says the launcher preference
/// names the runtime, which keeps a launch from replacing it.
pub(crate) fn vulnerable_java_findings(
    runtime: &JavaRuntime,
    cpu: &HostCpu,
    launcher_names_it: bool,
) -> Vec<Finding> {
    let summary = JavaRuntimeSummary::of_runtime(runtime);
    advisories_affecting(runtime.version, &runtime.arch, cpu)
        .into_iter()
        .map(|advisory| Finding {
            kind: FindingKind::JavaVulnerable {
                runtime: summary.clone(),
                replaced_at_launch: summary.managed
                    && advisory.fixed_in.is_some()
                    && !launcher_names_it,
                advisory,
            },
            fix: None,
        })
        .collect()
}

/// Whether a running process's executable lives under `home`.
///
/// Reads `/proc/<pid>/exe` for every process this user can inspect. A process
/// of another user cannot be read and does not run from a managed runtime,
/// which lives in this user's data directory.
fn runs_from(home: &Path) -> bool {
    let Ok(home) = std::fs::canonicalize(home) else {
        return false;
    };
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return false;
    };
    processes.flatten().any(|process| {
        process
            .file_name()
            .to_str()
            .is_some_and(|name| name.bytes().all(|byte| byte.is_ascii_digit()))
            && std::fs::read_link(process.path().join("exe"))
                .is_ok_and(|executable| executable.starts_with(&home))
    })
}

/// The directory a runtime's `bin/java` belongs to.
fn runtime_home(executable: &Path) -> Option<&Path> {
    executable.parent()?.parent()
}

impl App {
    /// The known advisories that affect `runtime` on this machine.
    #[must_use]
    pub fn java_advisories(&self, runtime: &JavaRuntime) -> Vec<AdvisoryMatch> {
        advisories_affecting(runtime.version, &runtime.arch, &self.host_cpu)
    }

    /// Whether the launcher preference names `runtime`.
    pub(crate) fn launcher_names_java(&self, runtime: &JavaRuntime) -> bool {
        self.java_settings()
            .preferred_path
            .and_then(|path| std::fs::canonicalize(path).ok())
            .is_some_and(|path| path == runtime.executable)
    }

    /// Replaces a managed runtime with the current build of the same major.
    ///
    /// Hosts and the launcher preference that named the old build are moved to
    /// the new one, and the old build is removed once nothing names it and no
    /// process runs from it. A host that is running keeps its setting, and the
    /// old build is kept for it.
    #[instrument(skip(self, reporter, cancel))]
    pub async fn replace_managed_java_runtime(
        &mut self,
        executable: &Path,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<ManagedJavaReplacement> {
        let staged = match self.stage_replacement(executable, reporter, cancel).await? {
            Ok(staged) => staged,
            Err(unchanged) => return Ok(unchanged),
        };
        let mut pins = self.move_host_pins(&staged, None)?;
        let mut moved_launcher = false;
        if pins.launcher {
            let mut settings = self.java_settings();
            settings.preferred_path = Some(staged.installation.runtime.executable.clone());
            self.set_java_settings(&settings)?;
            pins.launcher = false;
            moved_launcher = true;
        }
        self.finish_replacement(staged, pins, moved_launcher).await
    }

    /// Replaces the managed runtime a host's launch is about to run when a
    /// known advisory affects it and its release has a fixed build.
    ///
    /// Called while the launch holds the host, so `set_java` writes the host's
    /// own setting. Does nothing when the launcher preference names
    /// the runtime. A replacement that fails is logged and the launch goes
    /// ahead; only a cancellation ends it.
    pub(crate) async fn replace_vulnerable_java_before_launch(
        &self,
        host: InstalledHost,
        set_java: &mut dyn FnMut(&JavaOverride) -> CoreResult<()>,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<()> {
        let request = JavaPlanRequest {
            target: crate::diagnosis::java_target(host),
            cancel: cancel.clone(),
            ..JavaPlanRequest::default()
        };
        let Ok(plan) = self.plan_java_for_host(host, &request).await else {
            return Ok(());
        };
        if !plan.runtime.is_managed()
            || self.launcher_names_java(&plan.runtime)
            || !self
                .java_advisories(&plan.runtime)
                .iter()
                .any(|advisory| advisory.fixed_in.is_some())
        {
            return Ok(());
        }
        let launching = LaunchingHost { host, set_java };
        let replaced = async {
            let staged = match self
                .stage_replacement(&plan.runtime.executable, reporter, cancel)
                .await?
            {
                Ok(staged) => staged,
                Err(unchanged) => return Ok(unchanged),
            };
            let pins = self.move_host_pins(&staged, Some(launching))?;
            self.finish_replacement(staged, pins, false).await
        }
        .await;
        match replaced {
            Ok(replacement) if replacement.kept == Some(PreviousBuildKept::NoNewerBuild) => debug!(
                host = %host.id(),
                version = %replacement.previous.version_string,
                "no newer build replaces a managed java runtime a security advisory affects"
            ),
            Ok(replacement) => info!(
                host = %host.id(),
                previous = %replacement.previous.version_string,
                current = %replacement.installation.runtime.version_string,
                kept = ?replacement.kept,
                "installed a newer build of a managed java runtime a security advisory affects"
            ),
            Err(CoreError::Java(error)) if error.is_cancellation() => {
                return Err(CoreError::Java(error));
            }
            Err(error) => warn!(
                host = %host.id(),
                %error,
                "could not replace a managed java runtime a security advisory affects"
            ),
        }
        Ok(())
    }

    /// Installs the current build of the managed runtime's major.
    ///
    /// The inner `Err` is the finished result when no newer build exists.
    async fn stage_replacement(
        &self,
        executable: &Path,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> CoreResult<Result<StagedReplacement, ManagedJavaReplacement>> {
        if !self.is_managed_java(executable).await {
            return Err(JavaError::NotManaged {
                path: executable.to_path_buf(),
            }
            .into());
        }
        let previous = crate::app::probe_runtime(executable, JavaSourceKind::Managed).await?;
        let installation = self
            .install_java_with_maximum_update(previous.version.major, None, Some(reporter), cancel)
            .await?;
        if installation.runtime.version <= previous.version
            || installation.runtime.executable == previous.executable
        {
            let advisories = self.java_advisories(&previous);
            return Ok(Err(ManagedJavaReplacement {
                previous,
                installation,
                moved: Vec::new(),
                moved_launcher: false,
                kept: Some(PreviousBuildKept::NoNewerBuild),
                advisories,
            }));
        }
        Ok(Ok(StagedReplacement {
            previous,
            installation,
        }))
    }

    /// Points every host whose own setting names the previous build at the
    /// new one. A host that cannot be changed now is left as it was. The host
    /// a launch holds is written through the launch.
    fn move_host_pins(
        &self,
        staged: &StagedReplacement,
        mut launching: Option<LaunchingHost<'_>>,
    ) -> CoreResult<MovedPins> {
        let pins = self.java_pin_index()?.pins_for(&staged.previous);
        let replacement = JavaOverride::new(&staged.installation.runtime.executable);
        let mut moved = MovedPins {
            launcher: pins.launcher,
            ..MovedPins::default()
        };
        for pin in pins.hosts {
            let result = match (&mut launching, pin.host) {
                (Some(launching), host) if launching.host == host => {
                    (launching.set_java)(&replacement)
                }
                (_, InstalledHost::Instance(id)) => self
                    .set_client_java_override(id, Some(replacement.clone()))
                    .map(drop),
                (_, InstalledHost::Server(id)) => self
                    .set_server_java_override(id, Some(replacement.clone()))
                    .map(drop),
            };
            match result {
                Ok(()) => moved.moved.push(pin),
                Err(error) => {
                    warn!(host = %pin.host.id(), %error, "kept a host's java setting on the replaced build");
                    moved.blocked.push(pin);
                }
            }
        }
        Ok(moved)
    }

    /// Removes the previous build when nothing names it any more and no
    /// process runs from it.
    async fn finish_replacement(
        &self,
        staged: StagedReplacement,
        pins: MovedPins,
        moved_launcher: bool,
    ) -> CoreResult<ManagedJavaReplacement> {
        let StagedReplacement {
            previous,
            installation,
        } = staged;
        let kept = if !pins.blocked.is_empty() || pins.launcher {
            Some(PreviousBuildKept::StillNamed {
                hosts: pins.blocked,
                launcher: pins.launcher,
            })
        } else if runtime_home(&previous.executable).is_some_and(runs_from) {
            Some(PreviousBuildKept::InUse)
        } else {
            let cached = self.cached_java();
            self.remove_managed_java_runtime(&previous.executable)
                .await?;
            // The removal drops the cache. What it held is still right apart
            // from the two builds, and rescanning would fork every runtime.
            if let Some(inventory) = cached {
                let mut updated = ephervex_java::RuntimeInventory::clone(&inventory);
                updated
                    .runtimes
                    .retain(|runtime| runtime.executable != previous.executable);
                updated.remember(installation.runtime.clone());
                self.adopt_java_inventory(Arc::new(updated));
            }
            None
        };
        let advisories = self.java_advisories(&installation.runtime);
        info!(
            previous = %previous.version_string,
            current = %installation.runtime.version_string,
            removed = kept.is_none(),
            "installed the current build of a managed java runtime's release"
        );
        Ok(ManagedJavaReplacement {
            previous,
            installation,
            moved: pins.moved,
            moved_launcher,
            kept,
            advisories,
        })
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::PathBuf;

    use ephervex_model::{LoaderSelection, ServerId};
    use ephervex_storage::{NewClient, NewServer, Paths};
    use sha2::{Digest, Sha256};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::java_status::JavaStatusTone;
    use crate::test_fixtures::{fake_java, seed_minecraft};

    const FEATURES: [&str; 4] = ["avx512f", "avx512bw", "avx512vbmi", "bmi2"];
    const FIXED_RELEASE: &str = "jdk-21.0.13.1+1";
    const ARCHIVE_ROUTE: &str = "/download/OpenJDK21U-jdk_x64_linux_hotspot_21.0.13.1_1.tar.gz";

    /// A Temurin-shaped tarball whose `bin/java` reports 21.0.13.1.
    fn fixed_archive() -> Vec<u8> {
        let script = format!(
            "#!/bin/sh\ncat >&2 <<'EOF'\nProperty settings:\n    java.home = /opt/{FIXED_RELEASE}\n    \
             java.runtime.version = 21.0.13.1+1\n    java.vendor = Eclipse Adoptium\n    \
             java.version = 21.0.13.1\n    os.arch = amd64\nEOF\n"
        );
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_size(script.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(
                &mut header,
                format!("{FIXED_RELEASE}/bin/java"),
                script.as_bytes(),
            )
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap()
    }

    /// Serves 21.0.13.1 as the latest Temurin 21.
    async fn adoptium() -> MockServer {
        let server = MockServer::start().await;
        let archive = fixed_archive();
        let index = serde_json::json!([{
            "binary": {"package": {
                "link": format!("{}{ARCHIVE_ROUTE}", server.uri()),
                "name": "OpenJDK21U-jdk_x64_linux_hotspot_21.0.13.1_1.tar.gz",
                "checksum": hex::encode(Sha256::digest(&archive)),
                "size": archive.len(),
            }},
            "release_name": FIXED_RELEASE,
            "vendor": "eclipse",
        }]);
        Mock::given(method("GET"))
            .and(path("/v3/assets/latest/21/hotspot"))
            .respond_with(ResponseTemplate::new(200).set_body_json(index))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(ARCHIVE_ROUTE))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(archive))
            .mount(&server)
            .await;
        server
    }

    struct Fixture {
        _directory: tempfile::TempDir,
        _adoptium: MockServer,
        app: App,
        client: InstalledHost,
        server: ServerId,
        managed: PathBuf,
    }

    /// A 1.21.1 client and server on an AVX-512 VBMI machine, with one managed
    /// Temurin 21 of `version` installed.
    async fn fixture(version: &str) -> Fixture {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::rooted_at(directory.path());
        seed_minecraft(paths.cache_dir()).await;
        let adoptium = adoptium().await;
        let managed = fake_java(
            &paths.java_dir().join(format!("21/eclipse-jdk-{version}+7")),
            version,
        );
        let mut app = App::open_at(paths).unwrap();
        app.loopback_http = true;
        app.adoptium_base = Some(adoptium.uri());
        app.host_cpu = HostCpu::new("x86_64", FEATURES);
        let mut settings = app.java_settings();
        settings.auto_detect = true;
        settings.auto_download = false;
        app.set_java_settings(&settings).unwrap();
        let runtime = crate::app::probe_runtime(&managed, JavaSourceKind::Managed)
            .await
            .unwrap();
        app.use_java_inventory_for_test(vec![runtime]);
        let client = app
            .registry()
            .create_client(NewClient::new(
                "Vanilla",
                "1.21.1",
                LoaderSelection::vanilla(),
            ))
            .unwrap();
        app.registry().publish_client(&client).unwrap();
        let server = app
            .registry()
            .create_server(NewServer::new(
                "Server",
                "1.21.1",
                LoaderSelection::vanilla(),
            ))
            .unwrap();
        Fixture {
            _directory: directory,
            _adoptium: adoptium,
            app,
            client: InstalledHost::Instance(client.id),
            server: server.id,
            managed,
        }
    }

    fn vulnerable(findings: &[Finding]) -> Vec<(&AdvisoryMatch, bool)> {
        findings
            .iter()
            .filter_map(|finding| match &finding.kind {
                FindingKind::JavaVulnerable {
                    advisory,
                    replaced_at_launch,
                    ..
                } => Some((advisory, *replaced_at_launch)),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn an_affected_managed_runtime_is_a_problem_naming_the_advisory_and_the_fix() {
        let fixture = fixture("21.0.8").await;

        let status = fixture.app.host_java_status(fixture.client).await.unwrap();

        assert_eq!(status.tone(), JavaStatusTone::Problem);
        let found = vulnerable(&status.findings);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0.advisory.id, "CVE-2026-114938");
        assert_eq!(found[0].0.fixed_in.unwrap().to_string(), "21.0.13.1");
        assert!(
            found[0].1,
            "a managed runtime is replaced at the next launch"
        );

        let diagnosis = fixture
            .app
            .diagnose_host(
                fixture.client,
                crate::DiagnosisRequest::default(),
                &OperationReporter::silent("diagnosis"),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(vulnerable(&diagnosis.findings).len(), 1);
    }

    #[tokio::test]
    async fn a_fixed_build_or_a_processor_without_the_feature_is_not_flagged() {
        let fixed = fixture("21.0.13.1").await;
        let status = fixed.app.host_java_status(fixed.client).await.unwrap();
        assert!(vulnerable(&status.findings).is_empty());
        assert_eq!(status.tone(), JavaStatusTone::Healthy);

        let mut older_cpu = fixture("21.0.8").await;
        older_cpu.app.host_cpu = HostCpu::new("x86_64", ["avx512f", "avx512bw", "bmi2"]);
        let status = older_cpu
            .app
            .host_java_status(older_cpu.client)
            .await
            .unwrap();
        assert!(vulnerable(&status.findings).is_empty());
        assert_eq!(status.tone(), JavaStatusTone::Healthy);
    }

    #[tokio::test]
    async fn replacing_installs_the_current_build_moves_pins_and_removes_the_old_one() {
        let mut fixture = fixture("21.0.8").await;
        fixture
            .app
            .set_server_java_override(fixture.server, Some(JavaOverride::new(&fixture.managed)))
            .unwrap();

        let replacement = fixture
            .app
            .replace_managed_java_runtime(
                &fixture.managed,
                &OperationReporter::silent("replacing"),
                &CancellationToken::new(),
            )
            .await
            .unwrap();

        let installed = &replacement.installation.runtime;
        assert_eq!(installed.version.major, 21, "the major never changes");
        assert_eq!(installed.version_string, "21.0.13.1");
        assert_eq!(replacement.previous.version_string, "21.0.8");
        assert_eq!(replacement.kept, None);
        assert!(replacement.advisories.is_empty());
        assert_eq!(
            replacement
                .moved
                .iter()
                .map(|pin| pin.host)
                .collect::<Vec<_>>(),
            [InstalledHost::Server(fixture.server)]
        );
        assert!(!fixture.managed.exists(), "the old build is removed");
        assert_eq!(
            fixture.app.server(fixture.server).unwrap().java_override,
            Some(JavaOverride::new(&installed.executable))
        );
        let status = fixture.app.host_java_status(fixture.client).await.unwrap();
        assert_eq!(status.tone(), JavaStatusTone::Healthy);
        assert_eq!(
            status.runtime().map(|runtime| runtime.version.as_str()),
            Some("21.0.13.1")
        );
    }

    #[tokio::test]
    async fn replacing_the_current_build_changes_nothing() {
        let mut fixture = fixture("21.0.8").await;
        let reporter = OperationReporter::silent("replacing");
        let first = fixture
            .app
            .replace_managed_java_runtime(&fixture.managed, &reporter, &CancellationToken::new())
            .await
            .unwrap();

        let again = fixture
            .app
            .replace_managed_java_runtime(
                &first.installation.runtime.executable,
                &reporter,
                &CancellationToken::new(),
            )
            .await
            .unwrap();

        assert_eq!(again.kept, Some(PreviousBuildKept::NoNewerBuild));
        assert!(first.installation.runtime.executable.exists());
    }

    /// The forced replacement a launch of `host` runs, writing the host's own
    /// setting as a launch that holds it does.
    async fn launch_replacement(app: &App, host: InstalledHost) {
        let mut set_java = |java: &JavaOverride| -> CoreResult<()> {
            match host {
                InstalledHost::Instance(id) => {
                    app.registry_for_services().modify_client(id, |current| {
                        current.java_override = Some(java.clone());
                    })?;
                }
                InstalledHost::Server(_) => unreachable!("a server start writes through its claim"),
            }
            Ok(())
        };
        app.replace_vulnerable_java_before_launch(
            host,
            &mut set_java,
            &OperationReporter::silent("launching"),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_launch_replaces_an_affected_managed_runtime_first() {
        let fixture = fixture("21.0.8").await;

        launch_replacement(&fixture.app, fixture.client).await;

        assert!(!fixture.managed.exists());
        let status = fixture.app.host_java_status(fixture.client).await.unwrap();
        assert_eq!(
            status.runtime().map(|runtime| runtime.version.as_str()),
            Some("21.0.13.1")
        );
    }

    #[tokio::test]
    async fn a_launch_moves_its_own_hosts_pin_through_the_launch() {
        let fixture = fixture("21.0.8").await;
        let host = InstalledHost::Server(fixture.server);
        fixture
            .app
            .set_server_java_override(fixture.server, Some(JavaOverride::new(&fixture.managed)))
            .unwrap();
        // The start holds the server, so claiming it again would be refused.
        let (claim, mut record) = fixture.app.claim_stopped_server(fixture.server).unwrap();
        let services = fixture.app.registry_for_services();
        let mut set_java = |java: &JavaOverride| -> CoreResult<()> {
            record.java_override = Some(java.clone());
            services.update_server_committed_claimed(&mut record, &claim)?;
            Ok(())
        };

        fixture
            .app
            .replace_vulnerable_java_before_launch(
                host,
                &mut set_java,
                &OperationReporter::silent("starting"),
                &CancellationToken::new(),
            )
            .await
            .unwrap();

        let pinned = fixture.app.server(fixture.server).unwrap().java_override;
        assert_ne!(pinned, Some(JavaOverride::new(&fixture.managed)));
        assert!(!fixture.managed.exists());
    }

    #[tokio::test]
    async fn a_build_the_launcher_preference_names_is_left_and_not_promised() {
        let mut fixture = fixture("21.0.8").await;
        let mut settings = fixture.app.java_settings();
        settings.preferred_path = Some(fixture.managed.clone());
        fixture.app.set_java_settings(&settings).unwrap();

        launch_replacement(&fixture.app, fixture.client).await;

        assert!(fixture.managed.exists());
        let newer = fixture
            .managed
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        assert!(
            !newer.join("eclipse-jdk-21.0.13.1+1").exists(),
            "nothing is downloaded for it"
        );
        let status = fixture.app.host_java_status(fixture.client).await.unwrap();
        assert_eq!(
            vulnerable(&status.findings)
                .iter()
                .map(|found| found.1)
                .collect::<Vec<_>>(),
            [false],
            "a launch does not replace it, so the status does not say it will"
        );
    }

    #[tokio::test]
    async fn a_build_a_process_runs_from_is_kept() {
        let mut fixture = fixture("21.0.8").await;
        let home = fixture
            .managed
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let sleeper = home.join("bin/sleep");
        // Copied by a child process: a write descriptor this process opened
        // could leak into a concurrently forked test child and make the copy
        // busy when it is run.
        assert!(
            std::process::Command::new("cp")
                .arg("/bin/sleep")
                .arg(&sleeper)
                .status()
                .unwrap()
                .success()
        );
        let mut running = std::process::Command::new(&sleeper)
            .arg("60")
            .spawn()
            .unwrap();

        let replacement = fixture
            .app
            .replace_managed_java_runtime(
                &fixture.managed,
                &OperationReporter::silent("replacing"),
                &CancellationToken::new(),
            )
            .await;
        running.kill().unwrap();
        running.wait().unwrap();

        assert_eq!(replacement.unwrap().kept, Some(PreviousBuildKept::InUse));
        assert!(fixture.managed.exists());
        assert!(
            !runs_from(&home),
            "nothing runs from it once the process ended"
        );
    }

    #[tokio::test]
    async fn a_launch_on_a_system_runtime_replaces_nothing() {
        let fixture = fixture("21.0.8").await;
        // Only a system runtime is left to choose.
        std::fs::remove_dir_all(fixture.managed.parent().unwrap().parent().unwrap()).unwrap();
        let system = tempfile::tempdir().unwrap();
        let runtime =
            crate::app::probe_runtime(&fake_java(system.path(), "21.0.8"), JavaSourceKind::System)
                .await
                .unwrap();
        let system_java = runtime.executable.clone();
        fixture.app.use_java_inventory_for_test(vec![runtime]);

        launch_replacement(&fixture.app, fixture.client).await;

        let status = fixture.app.host_java_status(fixture.client).await.unwrap();
        assert_eq!(
            vulnerable(&status.findings),
            [(
                &advisories_affecting(
                    ephervex_java::JavaVersion::new(21, 0, 8),
                    "amd64",
                    &fixture.app.host_cpu
                )[0],
                false
            )],
            "a system runtime is reported, never replaced"
        );
        assert_eq!(
            status.runtime().map(|runtime| runtime.path.clone()),
            Some(system_java)
        );
    }

    #[tokio::test]
    async fn a_server_start_on_an_affected_runtime_warns_before_it_starts() {
        let mut fixture = fixture("21.0.8").await;
        std::fs::remove_dir_all(fixture.managed.parent().unwrap().parent().unwrap()).unwrap();
        let system = tempfile::tempdir().unwrap();
        let runtime =
            crate::app::probe_runtime(&fake_java(system.path(), "21.0.8"), JavaSourceKind::System)
                .await
                .unwrap();
        fixture.app.use_java_inventory_for_test(vec![runtime]);
        fixture.app.accept_server_eula().unwrap();
        let mut server = fixture.app.server(fixture.server).unwrap();
        server.installation = ephervex_model::ServerInstallation::Installed {
            launch: ephervex_model::ServerLaunch::Jar {
                path: ephervex_model::ServerRelativePath::new("server.jar").unwrap(),
            },
        };
        fixture
            .app
            .registry_for_services()
            .update_server(&mut server)
            .unwrap();
        let (observer, mut events) = ephervex_server::ServerObserver::channel();

        fixture
            .app
            .prepare_server_start(fixture.server, None, &observer, &CancellationToken::new())
            .await
            .unwrap();

        let warnings: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
            .filter_map(|event| match event {
                ephervex_server::ServerEvent::Warning(
                    warning @ ephervex_server::ServerWarning::VulnerableJava { .. },
                ) => Some(warning),
                ephervex_server::ServerEvent::Started { .. } => {
                    panic!("only preparing ran, so nothing started")
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            warnings,
            [ephervex_server::ServerWarning::VulnerableJava {
                advisory: "CVE-2026-114938 (Java4Shell)".to_owned(),
                version: "21.0.8".to_owned(),
                fixed_in: Some("21.0.13.1".to_owned()),
                mitigation: vec!["-XX:-UseBASE64Intrinsics".to_owned()],
            }]
        );
    }
}
