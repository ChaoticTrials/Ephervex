//! What a host's jars declare they require, as the host's loader reads it.
//!
//! Forge and NeoForge refuse to start when a loaded mod's required mod id is not
//! loaded, so the jars, not a catalog, decide which configurations can start.
//! Reading them needs no network, and the result does not depend on which
//! catalog recognized which jar. Mod isolation uses it to keep every round
//! loadable (ADR 0036).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use ephervex_minecraft::MinecraftVersionId;
use ephervex_model::LoaderKind;
use ephervex_pack::{DeclaredRequirements, ModMetadataFile, PackSide};

use crate::dependencies::GraphEntry;
use crate::{App, CoreResult, InstalledHost, ModPresence};

/// The first release whose NeoForge reads `neoforge.mods.toml`.
const NEOFORGE_METADATA_RENAMED_IN: &str = "1.20.5";
/// How many jars the cache remembers before it starts over.
const CACHE_CAPACITY: usize = 16_384;

/// What one host's jars require of each other.
#[derive(Debug, Default)]
pub(crate) struct DeclaredGraph {
    /// For each graph entry, the entries its declared requirements resolve to.
    pub(crate) requires: Vec<Vec<usize>>,
    /// For each graph entry, how much its jar said.
    pub(crate) states: Vec<DeclaredState>,
}

/// How much one jar said about what it requires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeclaredState {
    /// The loader reads no metadata from it, or it is not in the folder.
    Unreadable,
    /// Its metadata was read. `unprovided` are required mod ids no jar here provides.
    Read { unprovided: Vec<String> },
}

/// Jars already read, keyed by where they load from and what was on disk.
///
/// Toggling a mod renames its jar, so the key is the enabled spelling: the
/// content, and so the answer, is the same either way.
#[derive(Debug, Default)]
pub(crate) struct JarRequirementCache(Mutex<HashMap<JarKey, DeclaredRequirements>>);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct JarKey {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    file: ModMetadataFile,
    side: PackSide,
}

impl JarRequirementCache {
    fn get(&self, key: &JarKey) -> Option<DeclaredRequirements> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    fn insert(&self, key: JarKey, declared: DeclaredRequirements) {
        let mut cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= CACHE_CAPACITY {
            cache.clear();
        }
        cache.insert(key, declared);
    }
}

/// The metadata file the host's loader reads, or `None` when it loads no mods.
///
/// NeoForge renamed its file for Minecraft 1.20.5. A release this build cannot
/// rank is treated as newer, since every older one is recognized.
pub(crate) fn metadata_file_for(loader: LoaderKind, minecraft: &str) -> Option<ModMetadataFile> {
    match loader {
        LoaderKind::Vanilla => None,
        LoaderKind::Forge => Some(ModMetadataFile::ModsToml),
        LoaderKind::NeoForge => {
            let renamed = MinecraftVersionId::parse(NEOFORGE_METADATA_RENAMED_IN);
            match MinecraftVersionId::parse(minecraft).at_least(&renamed) {
                Some(false) => Some(ModMetadataFile::ModsToml),
                _ => Some(ModMetadataFile::NeoForgeModsToml),
            }
        }
    }
}

impl App {
    /// Reads what every present jar of a host declares and resolves each
    /// required mod id to one jar. `None` for a host whose loader loads no mods.
    pub(crate) fn declared_graph(
        &self,
        host: InstalledHost,
        entries: &[GraphEntry],
    ) -> CoreResult<Option<DeclaredGraph>> {
        let (minecraft, loader) = match host {
            InstalledHost::Instance(id) => {
                let record = self.current_client(id)?;
                (record.minecraft_version, record.loader.kind)
            }
            InstalledHost::Server(id) => {
                let record = self.server(id)?;
                (record.minecraft_version, record.loader.kind)
            }
        };
        let Some(file) = metadata_file_for(loader, &minecraft) else {
            return Ok(None);
        };
        let game_dir = self.host_layout(host)?.game_dir;
        let declared: Vec<Option<DeclaredRequirements>> = entries
            .iter()
            .map(|entry| {
                let entry = &entry.mod_entry;
                let on_disk = match entry.presence {
                    ModPresence::Installed => game_dir.join(&entry.logical_path),
                    ModPresence::Disabled => {
                        game_dir.join(ephervex_pack::disabled_path(&entry.logical_path))
                    }
                    ModPresence::Missing => return None,
                };
                Some(self.jar_requirements(
                    &game_dir.join(&entry.logical_path),
                    &on_disk,
                    file,
                    host.side(),
                ))
            })
            .collect();
        Ok(Some(resolve(entries, &declared)))
    }

    fn jar_requirements(
        &self,
        loads_from: &Path,
        on_disk: &Path,
        file: ModMetadataFile,
        side: PackSide,
    ) -> DeclaredRequirements {
        let Ok(metadata) = std::fs::metadata(on_disk) else {
            return DeclaredRequirements::default();
        };
        let key = JarKey {
            path: loads_from.to_path_buf(),
            len: metadata.len(),
            modified: metadata.modified().ok(),
            file,
            side,
        };
        if let Some(declared) = self.jar_requirement_cache().get(&key) {
            return declared;
        }
        let declared = ephervex_pack::declared_requirements(on_disk, file, side);
        self.jar_requirement_cache().insert(key, declared.clone());
        declared
    }
}

/// Resolves every required mod id to the one jar that provides it.
///
/// One mod id may be provided by several jars, typically a library packed
/// inside several mods. Every mod requiring it is pointed at the same jar,
/// so the requirements form one plain graph: a jar that loads now, then one
/// declaring the id itself rather than packing it, then the one providing the
/// most mod ids (the library rather than a mod that packs a copy), then path
/// order.
fn resolve(entries: &[GraphEntry], declared: &[Option<DeclaredRequirements>]) -> DeclaredGraph {
    let mut providers: BTreeMap<&str, Vec<(usize, bool)>> = BTreeMap::new();
    for (index, found) in declared.iter().enumerate() {
        let Some(found) = found else { continue };
        for id in &found.own_ids {
            providers.entry(id).or_default().push((index, true));
        }
        for id in &found.nested_ids {
            providers.entry(id).or_default().push((index, false));
        }
    }
    let provided_count = |index: usize| {
        declared[index]
            .as_ref()
            .map_or(0, |found| found.own_ids.len() + found.nested_ids.len())
    };
    let chosen: BTreeMap<&str, usize> = providers
        .into_iter()
        .filter_map(|(id, candidates)| {
            candidates
                .into_iter()
                .min_by_key(|&(index, own)| {
                    let entry = &entries[index].mod_entry;
                    (
                        entry.presence != ModPresence::Installed,
                        !own,
                        std::cmp::Reverse(provided_count(index)),
                        entry.logical_path.clone(),
                    )
                })
                .map(|(index, _)| (id, index))
        })
        .collect();

    let mut graph = DeclaredGraph::default();
    for (index, found) in declared.iter().enumerate() {
        let mut requires = Vec::new();
        let state = match found {
            Some(found) if found.readable => {
                let mut unprovided = Vec::new();
                for id in &found.requires {
                    match chosen.get(id.as_str()) {
                        Some(&provider) if provider != index => requires.push(provider),
                        Some(_) => {}
                        None => unprovided.push(id.clone()),
                    }
                }
                requires.sort_unstable();
                requires.dedup();
                DeclaredState::Read { unprovided }
            }
            _ => DeclaredState::Unreadable,
        };
        graph.requires.push(requires);
        graph.states.push(state);
    }
    graph
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neoforge_reads_its_own_file_from_the_release_that_renamed_it() {
        for (minecraft, expected) in [
            ("1.20.1", ModMetadataFile::ModsToml),
            ("1.20.4", ModMetadataFile::ModsToml),
            ("1.20.5", ModMetadataFile::NeoForgeModsToml),
            ("1.21.1", ModMetadataFile::NeoForgeModsToml),
            ("26.1", ModMetadataFile::NeoForgeModsToml),
        ] {
            assert_eq!(
                metadata_file_for(LoaderKind::NeoForge, minecraft),
                Some(expected),
                "{minecraft}"
            );
        }
        assert_eq!(
            metadata_file_for(LoaderKind::Forge, "1.21.1"),
            Some(ModMetadataFile::ModsToml)
        );
        assert_eq!(metadata_file_for(LoaderKind::Vanilla, "1.21.1"), None);
    }
}
