//! The provider boundary (ADR 0005).
//!
//! Four methods, each one something the mod browser actually needs. The trait
//! is deliberately not shaped around Modrinth's endpoint list: a provider that
//! has no notion of a version list, or that needs two calls to produce one,
//! implements these by doing that.
//!
//! # What the trait does *not* do
//!
//! It does not decide compatibility, choose a default version, or resolve a
//! dependency graph. Those are the same everywhere and live in
//! [`crate::model`] and [`crate::resolve`], so a second provider cannot arrive
//! at a different answer to "which version is newest and compatible" than the
//! first one did.

use async_trait::async_trait;
use ephervex_download::OperationReporter;
use ephervex_model::{LoaderKind, ModProvider};
use tokio_util::sync::CancellationToken;

use crate::error::{ModPlatformError, ModPlatformResult};
use crate::model::{
    InstanceTarget, ModProject, ModSearchQuery, ModSearchResults, ModVersionInfo, ProjectBatch,
    VersionBatch,
};

/// One mod catalog.
#[async_trait]
// `async_trait` marks each boxed future it returns `#[must_use]`.
#[allow(clippy::double_must_use)]
pub trait ModProviderApi: std::fmt::Debug + Send + Sync {
    /// Which catalog this is.
    fn provider(&self) -> ModProvider;

    /// This provider's own name for a loader, used in queries and in
    /// compatibility checks.
    ///
    /// `None` when the provider has no name for it, which is the honest answer
    /// for Vanilla: an instance with no mod loader cannot host mods, and the
    /// caller is expected to refuse rather than to search for nothing.
    fn loader_name(&self, loader: LoaderKind) -> Option<&'static str>;

    /// Searches for mods, annotated against the instance.
    async fn search(
        &self,
        target: &InstanceTarget,
        query: &ModSearchQuery,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ModPlatformResult<ModSearchResults>;

    /// One project, by id or by whatever human-typable reference the provider
    /// accepts.
    async fn project(
        &self,
        reference: &str,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ModPlatformResult<ModProject>;

    /// The versions of a project this instance could be offered.
    ///
    /// `target` is what the answer is *for*, not a filter the caller then has
    /// to reapply: compatibility is still decided here in [`crate::model`], by
    /// one implementation, so no provider can arrive at a different verdict
    /// than another.
    ///
    /// What each provider does with it differs, and the difference is real
    /// rather than incidental. A provider whose whole version list is one
    /// cacheable document returns all of it and lets the local check explain
    /// the versions that do not fit. A provider that pages its file listing
    /// cannot enumerate a decade of releases to answer one question, so it asks
    /// its own API for the release and loader in hand, at the cost of having
    /// nothing left to explain an incompatible version with.
    ///
    /// `project_id` is the provider's own id for the project, not a slug, and
    /// an implementation may return entries it did not check belong to it.
    /// Callers that show or act on the list use [`Self::project_versions`].
    async fn versions(
        &self,
        project_id: &str,
        target: &InstanceTarget,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ModPlatformResult<Vec<ModVersionInfo>>;

    /// [`Self::versions`], limited to releases `project_id` owns.
    ///
    /// An entry owned by another project would put that project's artifact and
    /// dependencies under this project's identity, so every list that is shown
    /// or resolved from goes through here.
    async fn project_versions(
        &self,
        project_id: &str,
        target: &InstanceTarget,
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ModPlatformResult<Vec<ModVersionInfo>> {
        let mut versions = self.versions(project_id, target, reporter, cancel).await?;
        versions.retain(|version| version.project_id == project_id);
        Ok(versions)
    }

    /// Several projects by id, in one request where the provider allows it.
    ///
    /// A finished plan needs each mod's declared client and server support, and
    /// asking for them one at a time would spend a rate-limit budget on round
    /// trips for a graph the resolver has already settled.
    ///
    /// Callers that describe projects use this: a project that is not a mod is
    /// reported in [`ProjectBatch::not_mods`] and the mods still come back.
    /// Order is not significant and an id may be missing from the answer.
    async fn project_batch_by_id(
        &self,
        ids: &[String],
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ModPlatformResult<ProjectBatch>;

    /// Several projects by id, every one of them a mod.
    ///
    /// The strict form of [`Self::project_batch_by_id`] for callers that act on
    /// the projects, such as the resolver: one that is not a mod is refused as
    /// `ProjectTypeUnsupported`, as a single lookup refuses it.
    async fn projects_by_id(
        &self,
        ids: &[String],
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ModPlatformResult<Vec<ModProject>> {
        let batch = self.project_batch_by_id(ids, reporter, cancel).await?;
        match batch.not_mods.into_iter().next() {
            Some(refused) => Err(ModPlatformError::ProjectTypeUnsupported {
                reference: refused.id,
                project_type: refused.project_type,
            }),
            None => Ok(batch.mods),
        }
    }

    /// Several versions by id, in one request where the provider allows it.
    ///
    /// Used when a dependency pins an exact version: those arrive in batches,
    /// and asking for them one at a time would spend a rate-limit budget on
    /// round trips.
    ///
    /// A relation in an answer that pinned a release and named no project
    /// comes back naming the project that release belongs to, where the
    /// provider can say.
    ///
    /// Order is not significant and an id may be missing from the answer. The
    /// resolver matches each version to a requested id and ignores the rest.
    async fn versions_by_id(
        &self,
        ids: &[String],
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ModPlatformResult<Vec<ModVersionInfo>>;

    /// The same lookup for a caller that only displays releases: a release the
    /// provider refuses to describe is reported in
    /// [`VersionBatch::refused`] and the others still come back.
    ///
    /// [`Self::versions_by_id`] stays strict because an install plan must not
    /// proceed past a release it was told about. A provider that cannot tell
    /// one refused release from a failed lookup answers all or nothing, which
    /// is what this default does.
    async fn versions_by_id_partial(
        &self,
        ids: &[String],
        reporter: &OperationReporter,
        cancel: &CancellationToken,
    ) -> ModPlatformResult<VersionBatch> {
        Ok(VersionBatch {
            versions: self.versions_by_id(ids, reporter, cancel).await?,
            refused: Vec::new(),
        })
    }
}

/// The loader name a target resolves to, or a refusal.
///
/// One definition of "this instance cannot host mods", so the CLI, the services
/// layer, and the provider cannot disagree about it.
pub fn loader_name_for(
    provider: &dyn ModProviderApi,
    target: &InstanceTarget,
) -> ModPlatformResult<&'static str> {
    provider
        .loader_name(target.loader)
        .ok_or(ModPlatformError::LoaderCannotHostMods {
            loader: target.loader,
        })
}
