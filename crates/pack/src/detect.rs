//! Working out what an imported archive actually is (format detection).
//!
//! # Why detection is not the Modrinth importer's job
//!
//! The import workflow opens with one file chooser and three possible answers,
//! and the user picks a file rather than a format. Detection therefore belongs
//! to the import pipeline rather than to any one provider: it looks at what the
//! archive *contains*, so a `.mrpack` renamed to `.zip` and a CurseForge export
//! renamed to `.mrpack` are both identified correctly.
//!
//! A format is recognized here whether or not this build can import it. A
//! precise unsupported-format error is more useful than "this is not a pack."
//! Recognition does not make a format part of the supported import scope, and
//! the recognizer remains provider-independent plumbing.

use std::fmt;
use std::path::Path;

use ephervex_model::ImportSourceKind;

/// The archive shapes the import pipeline recognizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PackFormat {
    /// A Modrinth `.mrpack`: `modrinth.index.json` at the archive root, or
    /// under the one directory a re-zipped folder adds.
    ModrinthPack,
    /// A CurseForge export: `manifest.json` at the archive root (or under the
    /// one directory a re-zipped folder adds), normally with an `overrides/`
    /// directory beside it.
    CurseForgePack,
    /// A Prism-compatible instance export: `mmc-pack.json`, usually with an
    /// `instance.cfg`, either at the root or under a single wrapper directory.
    PrismExport,
    /// Not an archive: a crash report or `latest.log` whose mod list records
    /// each jar's hashes (see [`crate::logged_mods`]).
    LoggedModList,
}

impl PackFormat {
    /// The manifest entry that identifies this format, for the formats that
    /// are archives.
    #[must_use]
    pub const fn manifest_entry(self) -> Option<&'static str> {
        match self {
            Self::ModrinthPack => Some(MODRINTH_INDEX),
            Self::CurseForgePack => Some(CURSEFORGE_MANIFEST),
            Self::PrismExport => Some(PRISM_PACK),
            Self::LoggedModList => None,
        }
    }

    /// How an instance imported from this format records where it came from.
    #[must_use]
    pub const fn source_kind(self) -> ImportSourceKind {
        match self {
            Self::ModrinthPack => ImportSourceKind::ModrinthPack,
            Self::CurseForgePack => ImportSourceKind::CurseForgePack,
            Self::PrismExport => ImportSourceKind::PrismExport,
            Self::LoggedModList => ImportSourceKind::LoggedModList,
        }
    }

    /// Whether this build can import this format.
    ///
    /// False is not a defect: it is the honest answer for a recognized format
    /// whose importer is not available.
    #[must_use]
    pub const fn is_implemented(self) -> bool {
        matches!(
            self,
            Self::ModrinthPack | Self::CurseForgePack | Self::PrismExport | Self::LoggedModList
        )
    }

    /// Whether importing this format needs a provider credential before its
    /// declared files can be resolved.
    ///
    /// Detection and manifest parsing never do: reading what is already in the
    /// archive is a local operation, and a launcher that cannot even say what a
    /// file is without a key is worse than one that says what it is and what it
    /// still needs.
    #[must_use]
    pub const fn needs_provider_credential(self) -> bool {
        matches!(self, Self::CurseForgePack)
    }
}

impl fmt::Display for PackFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Provider names are product names and stay untranslated.
        formatter.write_str(match self {
            Self::ModrinthPack => "Modrinth",
            Self::CurseForgePack => "CurseForge",
            Self::PrismExport => "Prism",
            Self::LoggedModList => "Mod list",
        })
    }
}

/// `modrinth.index.json` - the Modrinth modpack format's manifest.
pub const MODRINTH_INDEX: &str = "modrinth.index.json";
/// `manifest.json` - the CurseForge export's manifest.
pub const CURSEFORGE_MANIFEST: &str = "manifest.json";
/// `mmc-pack.json` - the component list in a Prism-compatible export.
pub const PRISM_PACK: &str = "mmc-pack.json";
/// `instance.cfg` - the settings file beside the component list in a
/// Prism-compatible export.
pub const INSTANCE_CONFIG: &str = "instance.cfg";

/// Where in an archive a recognized pack keeps its own files.
///
/// Detection and every later read agree on this one answer: the manifest, the
/// override layers, and the retained copy of the manifest are all resolved
/// against [`Self::wrapper`], never against a root each reader guesses for
/// itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PackLocation {
    pub(crate) format: PackFormat,
    /// The single directory the pack's files sit under, or `None` when they sit
    /// at the archive root.
    pub(crate) wrapper: Option<String>,
}

/// Identifies an archive from the entry names it contains.
///
/// Takes names rather than an archive so it can be unit-tested against a list
/// and reused by any reader. Matching is exact on the archive root first, then
/// on one level of wrapper directory - Prism exports habitually wrap everything
/// in a directory named after the instance, and a user who re-zipped a folder
/// produces the same shape for the other two.
#[must_use]
pub fn identify<'a>(entries: impl IntoIterator<Item = &'a str>) -> Option<PackFormat> {
    locate(entries).map(|location| location.format)
}

/// Identifies an archive and says where its files live.
///
/// Entries are visited in the order given. A manifest at the archive root
/// outranks any wrapped one, and among wrapped manifests the first wins, so the
/// answer is a function of the archive alone.
pub(crate) fn locate(entries: impl IntoIterator<Item = impl AsRef<str>>) -> Option<PackLocation> {
    let mut first_wrapped: Option<PackLocation> = None;

    for entry in entries {
        let entry = entry.as_ref();
        // A directory entry named like a manifest is not a manifest.
        if is_directory_name(entry) {
            continue;
        }
        let Some(parts) = entry_components(entry) else {
            continue;
        };
        match parts.as_slice() {
            [name] => {
                if let Some(format) = format_of(name) {
                    return Some(PackLocation {
                        format,
                        wrapper: None,
                    });
                }
            }
            // One level of wrapper directory, and only one: deeper matches are
            // as likely to be a pack that ships another pack's manifest as a
            // payload. `..` is never a directory a pack lives in.
            [directory, name] if directory != ".." && first_wrapped.is_none() => {
                if let Some(format) = format_of(name) {
                    first_wrapped = Some(PackLocation {
                        format,
                        wrapper: Some(directory.clone()),
                    });
                }
            }
            _ => {}
        }
    }
    first_wrapped
}

/// Splits an entry name into the components extraction will read it as.
///
/// Backslashes separate like slashes, and empty and `.` components (a leading
/// `./`, a doubled slash) are dropped. `..` is kept as a component rather than
/// resolved: it can never match a manifest or a wrapper, and an entry using it
/// still counts as being where it claims so extraction, which refuses it, gets
/// to see it. Returns `None` for a name with nothing in it.
pub(crate) fn entry_components(name: &str) -> Option<Vec<String>> {
    let parts: Vec<String> = name
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .map(ToOwned::to_owned)
        .collect();
    (!parts.is_empty()).then_some(parts)
}

/// Whether an entry name is a directory entry rather than a file.
pub(crate) fn is_directory_name(name: &str) -> bool {
    name.ends_with(['/', '\\'])
}

/// Which format a root-level entry name identifies.
fn format_of(name: &str) -> Option<PackFormat> {
    match name {
        MODRINTH_INDEX => Some(PackFormat::ModrinthPack),
        CURSEFORGE_MANIFEST => Some(PackFormat::CurseForgePack),
        PRISM_PACK => Some(PackFormat::PrismExport),
        _ => None,
    }
}

/// Whether a filename carries the Modrinth pack extension.
///
/// Advisory only - the archive's contents decide (see [`identify`]) - but the
/// extension is what a file chooser filters on, so it is worth naming once.
#[must_use]
pub fn has_mrpack_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mrpack"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_modrinth_pack_is_identified_by_its_index() {
        assert_eq!(
            identify(["modrinth.index.json", "overrides/config/a.toml"]),
            Some(PackFormat::ModrinthPack)
        );
    }

    #[test]
    fn a_curseforge_export_is_identified_by_its_manifest() {
        assert_eq!(
            identify(["manifest.json", "overrides/mods/a.jar"]),
            Some(PackFormat::CurseForgePack)
        );
        assert!(PackFormat::CurseForgePack.is_implemented());
    }

    #[test]
    fn a_prism_export_is_identified_by_its_component_list() {
        assert_eq!(
            identify(["mmc-pack.json", "instance.cfg", "minecraft/options.txt"]),
            Some(PackFormat::PrismExport)
        );
        assert!(PackFormat::PrismExport.is_implemented());
        assert!(!PackFormat::PrismExport.needs_provider_credential());
    }

    #[test]
    fn only_the_format_whose_files_live_behind_an_api_needs_a_credential() {
        assert!(PackFormat::CurseForgePack.needs_provider_credential());
        assert!(!PackFormat::ModrinthPack.needs_provider_credential());
    }

    #[test]
    fn an_unrelated_archive_is_not_a_curseforge_export_because_of_a_similar_name() {
        // Detection is on the exact manifest entry, at the root or under one
        // wrapper directory. Nothing else counts.
        for entries in [
            vec!["manifest.json.txt", "readme.md"],
            vec!["my-manifest.json"],
            vec!["docs/manifest.json/notes.txt"],
            vec!["a/b/manifest.json"],
        ] {
            assert_eq!(identify(entries.clone()), None, "{entries:?}");
        }
    }

    #[test]
    fn one_wrapper_directory_is_seen_through_but_not_two() {
        assert_eq!(
            identify(["My Instance/mmc-pack.json", "My Instance/instance.cfg"]),
            Some(PackFormat::PrismExport)
        );
        assert_eq!(identify(["a/b/modrinth.index.json"]), None);
    }

    #[test]
    fn an_extension_alone_identifies_nothing() {
        assert!(has_mrpack_extension(Path::new("report.MRPACK")));
        assert!(!has_mrpack_extension(Path::new("report.zip")));
        assert_eq!(identify(["random.txt"]), None);
    }

    #[test]
    fn a_root_match_outranks_a_wrapped_one() {
        // A pack that ships another launcher's manifest inside a folder is
        // still the format its own root says it is.
        assert_eq!(
            identify(["wrapper/manifest.json", "modrinth.index.json"]),
            Some(PackFormat::ModrinthPack)
        );
    }

    #[test]
    fn each_format_maps_to_its_own_import_source_kind() {
        assert_eq!(
            PackFormat::ModrinthPack.source_kind(),
            ImportSourceKind::ModrinthPack
        );
        assert_eq!(
            PackFormat::CurseForgePack.source_kind(),
            ImportSourceKind::CurseForgePack
        );
        assert_eq!(
            PackFormat::PrismExport.source_kind(),
            ImportSourceKind::PrismExport
        );
        assert_eq!(PackFormat::ModrinthPack.to_string(), "Modrinth");
    }

    #[test]
    fn detection_reports_the_wrapper_directory_the_pack_lives_in() {
        let located = locate(["My Pack/modrinth.index.json", "My Pack/overrides/a.toml"])
            .expect("a wrapped Modrinth pack");
        assert_eq!(located.format, PackFormat::ModrinthPack);
        assert_eq!(located.wrapper.as_deref(), Some("My Pack"));

        for name in ["modrinth.index.json", "./modrinth.index.json"] {
            let located = locate([name]).expect("a root-level Modrinth pack");
            assert_eq!(located.wrapper, None, "{name}");
        }
        let located = locate(["./My Pack\\manifest.json"]).expect("a wrapped export");
        assert_eq!(located.format, PackFormat::CurseForgePack);
        assert_eq!(located.wrapper.as_deref(), Some("My Pack"));
    }

    #[test]
    fn a_directory_entry_named_like_a_manifest_is_not_a_manifest() {
        assert_eq!(identify(["manifest.json/", "wrapper/manifest.json/"]), None);
    }

    #[test]
    fn a_parent_directory_component_is_never_a_wrapper() {
        assert_eq!(identify(["../modrinth.index.json"]), None);
    }

    #[test]
    fn the_first_wrapped_manifest_decides_the_root() {
        let located = locate(["A/manifest.json", "B/modrinth.index.json"]).expect("wrapped");
        assert_eq!(located.format, PackFormat::CurseForgePack);
        assert_eq!(located.wrapper.as_deref(), Some("A"));
    }
}
