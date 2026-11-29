//! What digest lookups proved about jars no recipe records.
//!
//! A jar somebody copied into `mods/` is identified by hashing it and asking
//! the catalogs. A host with a recipe records the answer there. A host without
//! one has nothing to record into, and finding a jar is not installing one, so
//! the answer is kept here instead. Every reader of the host's mods then sees
//! the identity the lookup proved, not only the one list that ran it.
//!
//! An answer describes bytes, not a path. It holds while the file keeps the
//! size and modification time it had when it was hashed, and anything else is
//! identified again. Turning a jar off or on renames it and keeps both, so the
//! answer survives that. One logical path can hold two files at once, `a.jar`
//! and `a.jar.disabled`, so each path keeps one answer per file, told apart by
//! that stamp.
//!
//! Never authoritative about what a host contains: nothing here adds, removes,
//! or claims a mod. A missing, unreadable, or foreign file means the jars are
//! identified again on the next refresh.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use ephervex_mod_platform::SideSupport;
use ephervex_model::{Hash, ModProvider};
use ephervex_pack::{MODS_DIR, ModIdentity, ProviderFileIdentity, RecipeRelation, disabled_path};
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::mods::ModPresence;

/// Bumped when an entry's shape changes. A file written with another version
/// is discarded and its jars are identified again.
const IDENTIFIED_JARS_VERSION: u32 = 1;

/// The file as it is written.
#[derive(Debug, Serialize, Deserialize)]
struct IdentifiedJarsFile {
    version: u32,
    jars: BTreeMap<PathBuf, Vec<IdentifiedFile>>,
}

/// What proves a file is still the one that was hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileStamp {
    size: u64,
    modified_secs: u64,
    modified_nanos: u32,
}

impl FileStamp {
    /// The stamp of a regular file, or `None` for anything else.
    ///
    /// A symlink is not followed: `mods/` listing ignores one, so it is never a
    /// jar to describe.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if !metadata.is_file() {
            return None;
        }
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            size: metadata.len(),
            modified_secs: modified.as_secs(),
            modified_nanos: modified.subsec_nanos(),
        })
    }
}

/// The side support a recognized release declared, as written to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DeclaredSide {
    Required,
    Optional,
    Unsupported,
    Unknown,
}

impl From<SideSupport> for DeclaredSide {
    fn from(side: SideSupport) -> Self {
        match side {
            SideSupport::Required => Self::Required,
            SideSupport::Optional => Self::Optional,
            SideSupport::Unsupported => Self::Unsupported,
            SideSupport::Unknown => Self::Unknown,
        }
    }
}

impl From<DeclaredSide> for SideSupport {
    fn from(side: DeclaredSide) -> Self {
        match side {
            DeclaredSide::Required => Self::Required,
            DeclaredSide::Optional => Self::Optional,
            DeclaredSide::Unsupported => Self::Unsupported,
            DeclaredSide::Unknown => Self::Unknown,
        }
    }
}

/// What one lookup proved about one jar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct IdentifiedFile {
    stamp: FileStamp,
    sha1: Hash,
    identity: ProviderFileIdentity,
    relations: Vec<RecipeRelation>,
    client_side: DeclaredSide,
    server_side: DeclaredSide,
}

impl IdentifiedFile {
    pub(crate) fn new(
        stamp: FileStamp,
        sha1: Hash,
        identity: ProviderFileIdentity,
        relations: Vec<RecipeRelation>,
        (client, server): (SideSupport, SideSupport),
    ) -> Self {
        Self {
            stamp,
            sha1,
            identity,
            relations,
            client_side: client.into(),
            server_side: server.into(),
        }
    }

    pub(crate) fn identity(&self) -> ModIdentity {
        self.identity.resolution()
    }

    pub(crate) const fn sha1(&self) -> &Hash {
        &self.sha1
    }

    pub(crate) fn relations(&self) -> &[RecipeRelation] {
        &self.relations
    }

    pub(crate) fn declared_sides(&self) -> (SideSupport, SideSupport) {
        (self.client_side.into(), self.server_side.into())
    }

    pub(crate) const fn stamp(&self) -> FileStamp {
        self.stamp
    }

    /// Whether the file at `game_dir`, under the name `presence` says it has,
    /// is still the one that was hashed.
    fn holds(&self, game_dir: &Path, logical_path: &Path, presence: ModPresence) -> bool {
        let installed = game_dir.join(logical_path);
        let path = match presence {
            ModPresence::Installed => installed,
            ModPresence::Disabled => disabled_path(&installed),
            ModPresence::Missing => return false,
        };
        FileStamp::of(&path) == Some(self.stamp)
    }

    /// Whether either spelling of the jar is still the file that was hashed.
    fn holds_either_spelling(&self, game_dir: &Path, logical_path: &Path) -> bool {
        self.holds(game_dir, logical_path, ModPresence::Installed)
            || self.holds(game_dir, logical_path, ModPresence::Disabled)
    }
}

/// One host's identified jars, keyed by logical path, one answer per file.
#[derive(Debug, Default)]
pub(crate) struct IdentifiedJars {
    jars: BTreeMap<PathBuf, Vec<IdentifiedFile>>,
}

impl IdentifiedJars {
    /// What the host at `root` has on record. Any failure is an empty answer.
    pub(crate) fn read(root: &Path) -> Self {
        let path = ephervex_storage::metadata::identified_jars_path(root);
        let body = match std::fs::read(&path) {
            Ok(body) => body,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    debug!(path = %path.display(), %error, "ignoring unreadable jar identifications");
                }
                return Self::default();
            }
        };
        match serde_json::from_slice::<IdentifiedJarsFile>(&body) {
            Ok(file) if file.version == IDENTIFIED_JARS_VERSION => Self {
                // A key is only ever looked up, but one that does not name a
                // jar directly in `mods/` was not written by this launcher.
                jars: file
                    .jars
                    .into_iter()
                    .filter(|(logical_path, _)| is_mod_jar_path(logical_path))
                    .collect(),
            },
            Ok(file) => {
                debug!(
                    path = %path.display(),
                    found = file.version,
                    expected = IDENTIFIED_JARS_VERSION,
                    "ignoring jar identifications from another version"
                );
                Self::default()
            }
            Err(error) => {
                debug!(path = %path.display(), %error, "ignoring unreadable jar identifications");
                Self::default()
            }
        }
    }

    /// The identification of the jar at `logical_path`, when the file is still
    /// the one that was hashed.
    pub(crate) fn holding(
        &self,
        game_dir: &Path,
        logical_path: &Path,
        presence: ModPresence,
    ) -> Option<&IdentifiedFile> {
        self.jars
            .get(logical_path)?
            .iter()
            .find(|found| found.holds(game_dir, logical_path, presence))
    }

    /// Keeps `identified` as the answer for the file it was hashed from,
    /// replacing an earlier answer for that same file.
    pub(crate) fn remember(&mut self, logical_path: PathBuf, identified: IdentifiedFile) {
        let answers = self.jars.entry(logical_path).or_default();
        answers.retain(|found| found.stamp != identified.stamp);
        answers.push(identified);
    }

    /// Drops every answer whose file is gone or no longer the one hashed.
    pub(crate) fn forget_stale(&mut self, game_dir: &Path) {
        self.jars.retain(|logical_path, answers| {
            answers.retain(|found| found.holds_either_spelling(game_dir, logical_path));
            !answers.is_empty()
        });
    }

    /// Records the relations a catalog stated for one release, on every jar
    /// identified as that release. Returns how many changed and how many
    /// already said the same, leaving out jars at `recorded_elsewhere`, whose
    /// answer a recipe keeps.
    pub(crate) fn record_relations(
        &mut self,
        catalog: ModProvider,
        version_id: &str,
        relations: &[RecipeRelation],
        recorded_elsewhere: &BTreeSet<PathBuf>,
    ) -> (usize, usize) {
        let mut recorded = 0;
        let mut unchanged = 0;
        let answers = self
            .jars
            .iter_mut()
            .filter(|(logical_path, _)| !recorded_elsewhere.contains(*logical_path))
            .flat_map(|(_, answers)| answers);
        for found in answers {
            if found.identity.provider != Some(catalog)
                || found.identity.version_id.as_deref() != Some(version_id)
            {
                continue;
            }
            if found.relations == relations {
                unchanged += 1;
            } else {
                found.relations = relations.to_vec();
                recorded += 1;
            }
        }
        (recorded, unchanged)
    }

    /// Publishes the record for the host at `root`, compact and atomically.
    pub(crate) fn write(&self, root: &Path) -> std::io::Result<()> {
        let path = ephervex_storage::metadata::identified_jars_path(root);
        if self.jars.is_empty() {
            return match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        let file = IdentifiedJarsFile {
            version: IDENTIFIED_JARS_VERSION,
            jars: self.jars.clone(),
        };
        let body = serde_json::to_vec(&file).map_err(std::io::Error::other)?;
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        ephervex_storage::write_bytes_atomic(
            &path,
            &body,
            ephervex_storage::AtomicWriteOptions::default(),
        )
    }
}

/// Whether `logical_path` is `mods/<name>.jar`, the only place a hand-placed
/// jar is listed from.
fn is_mod_jar_path(logical_path: &Path) -> bool {
    let mut components = logical_path.components();
    matches!(
        (components.next(), components.next(), components.next()),
        (Some(Component::Normal(dir)), Some(Component::Normal(name)), None)
            if dir == MODS_DIR
                && Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("jar"))
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use ephervex_model::HashAlgorithm;

    use super::*;

    fn identity() -> ProviderFileIdentity {
        ProviderFileIdentity {
            provider: Some(ModProvider::Modrinth),
            project_id: Some("proj".to_owned()),
            version_id: Some("ver".to_owned()),
            file_id: None,
        }
    }

    fn sha1() -> Hash {
        Hash::new(HashAlgorithm::Sha1, &"a".repeat(40)).expect("hash")
    }

    fn host() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let game_dir = root.join("minecraft");
        std::fs::create_dir_all(game_dir.join("mods")).expect("mods");
        (dir, root, game_dir)
    }

    fn identified(path: &Path) -> IdentifiedFile {
        IdentifiedFile::new(
            FileStamp::of(path).expect("stamp"),
            sha1(),
            identity(),
            Vec::new(),
            (SideSupport::Required, SideSupport::Unknown),
        )
    }

    #[test]
    fn an_identification_is_read_back_while_the_file_is_unchanged() {
        let (_dir, root, game_dir) = host();
        let jar = game_dir.join("mods/a.jar");
        std::fs::write(&jar, b"jar").expect("jar");
        let mut jars = IdentifiedJars::default();
        jars.remember(PathBuf::from("mods/a.jar"), identified(&jar));
        jars.write(&root).expect("write");

        let read = IdentifiedJars::read(&root);
        let found = read
            .holding(&game_dir, Path::new("mods/a.jar"), ModPresence::Installed)
            .expect("still holds");
        assert_eq!(found.identity().project_id(), Some("proj"));
        assert_eq!(
            found.declared_sides(),
            (SideSupport::Required, SideSupport::Unknown)
        );
    }

    #[test]
    fn a_jar_whose_size_changed_is_no_longer_identified() {
        let (_dir, root, game_dir) = host();
        let jar = game_dir.join("mods/a.jar");
        std::fs::write(&jar, b"jar").expect("jar");
        let mut jars = IdentifiedJars::default();
        jars.remember(PathBuf::from("mods/a.jar"), identified(&jar));
        jars.write(&root).expect("write");

        std::fs::write(&jar, b"another jar").expect("replace");
        let read = IdentifiedJars::read(&root);
        assert!(
            read.holding(&game_dir, Path::new("mods/a.jar"), ModPresence::Installed)
                .is_none()
        );
    }

    #[test]
    fn a_jar_turned_off_keeps_its_identification() {
        let (_dir, _root, game_dir) = host();
        let jar = game_dir.join("mods/a.jar");
        std::fs::write(&jar, b"jar").expect("jar");
        let mut jars = IdentifiedJars::default();
        jars.remember(PathBuf::from("mods/a.jar"), identified(&jar));

        std::fs::rename(&jar, disabled_path(&jar)).expect("disable");
        assert!(
            jars.holding(&game_dir, Path::new("mods/a.jar"), ModPresence::Disabled)
                .is_some()
        );
        jars.forget_stale(&game_dir);
        assert_eq!(jars.jars.len(), 1, "a toggle keeps the answer");
    }

    #[test]
    fn a_jar_under_both_spellings_keeps_one_answer_per_file() {
        let (_dir, root, game_dir) = host();
        let enabled = game_dir.join("mods/a.jar");
        let disabled = disabled_path(&enabled);
        std::fs::write(&enabled, b"the enabled build").expect("jar");
        std::fs::write(&disabled, b"the disabled one").expect("jar");
        let mut other = identity();
        other.version_id = Some("older".to_owned());
        let mut jars = IdentifiedJars::default();
        jars.remember(PathBuf::from("mods/a.jar"), identified(&enabled));
        jars.remember(
            PathBuf::from("mods/a.jar"),
            IdentifiedFile::new(
                FileStamp::of(&disabled).expect("stamp"),
                sha1(),
                other,
                Vec::new(),
                (SideSupport::Unknown, SideSupport::Unknown),
            ),
        );
        jars.forget_stale(&game_dir);
        jars.write(&root).expect("write");

        let read = IdentifiedJars::read(&root);
        let version = |presence| {
            read.holding(&game_dir, Path::new("mods/a.jar"), presence)
                .and_then(|found| found.identity().version_id().map(ToOwned::to_owned))
        };
        assert_eq!(version(ModPresence::Installed).as_deref(), Some("ver"));
        assert_eq!(version(ModPresence::Disabled).as_deref(), Some("older"));
    }

    #[test]
    fn a_deleted_jar_is_forgotten() {
        let (_dir, _root, game_dir) = host();
        let jar = game_dir.join("mods/a.jar");
        std::fs::write(&jar, b"jar").expect("jar");
        let mut jars = IdentifiedJars::default();
        jars.remember(PathBuf::from("mods/a.jar"), identified(&jar));
        std::fs::remove_file(&jar).expect("delete");
        jars.forget_stale(&game_dir);
        assert!(jars.jars.is_empty());
    }

    #[test]
    fn the_document_is_compact() {
        let (_dir, root, game_dir) = host();
        let jar = game_dir.join("mods/a.jar");
        std::fs::write(&jar, b"jar").expect("jar");
        let mut jars = IdentifiedJars::default();
        jars.remember(PathBuf::from("mods/a.jar"), identified(&jar));
        jars.write(&root).expect("write");
        let body = std::fs::read_to_string(ephervex_storage::metadata::identified_jars_path(&root))
            .expect("read");
        assert!(!body.contains('\n'), "{body}");
    }

    #[test]
    fn a_key_outside_the_mods_folder_is_ignored() {
        let (_dir, root, _game_dir) = host();
        let entry = serde_json::to_value(IdentifiedFile::new(
            FileStamp {
                size: 1,
                modified_secs: 1,
                modified_nanos: 0,
            },
            sha1(),
            identity(),
            Vec::new(),
            (SideSupport::Unknown, SideSupport::Unknown),
        ))
        .expect("entry");
        let body = serde_json::json!({
            "version": IDENTIFIED_JARS_VERSION,
            "jars": { "../escape.jar": [entry.clone()], "mods/a.jar": [entry] },
        });
        let path = ephervex_storage::metadata::identified_jars_path(&root);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(&path, body.to_string()).expect("write");

        let read = IdentifiedJars::read(&root);
        assert_eq!(
            read.jars.keys().collect::<Vec<_>>(),
            vec![&PathBuf::from("mods/a.jar")]
        );
    }

    #[test]
    fn a_file_from_another_version_is_discarded() {
        let (_dir, root, _game_dir) = host();
        let path = ephervex_storage::metadata::identified_jars_path(&root);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(&path, r#"{"version":999,"jars":{}}"#).expect("write");
        assert!(IdentifiedJars::read(&root).jars.is_empty());
    }
}
