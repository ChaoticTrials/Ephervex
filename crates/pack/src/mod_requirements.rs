//! The mod ids a jar requires, read from the metadata Forge and NeoForge read.
//!
//! Both loaders refuse to start when a required dependency of a loaded mod is
//! missing. The jar states those dependencies in the same file that declares its
//! mod ids, so they can be known without a catalog. A jar packed inside another
//! (jar-in-jar) loads with it, so the mods it declares and requires count as the
//! outer jar's.
//!
//! Jars are untrusted input. Entries are read into memory under fixed ceilings,
//! nested jars to a bounded depth and count, and nothing is extracted. A jar
//! that cannot be read declares nothing.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use tracing::debug;

use crate::archive::{ExtractionLimits, PackArchive};
use crate::mod_ids::{FORGE_METADATA, NEOFORGE_METADATA, is_plausible_mod_id};
use crate::recipe::PackSide;

/// Where Forge and NeoForge list the jars packed inside a jar.
const JAR_IN_JAR_METADATA: &str = "META-INF/jarjar/metadata.json";

/// Dependency ids the loader or the game provides, never a jar in the folder.
const BUILT_IN_MOD_IDS: &[&str] = &[
    "minecraft",
    "forge",
    "neoforge",
    "fml",
    "javafml",
    "lowcodefml",
    "mclanguage",
];

/// The largest metadata file that is parsed.
const MAX_METADATA_BYTES: usize = 1024 * 1024;
/// How deep jars packed inside jars are followed.
const MAX_NESTING_DEPTH: usize = 3;
/// How many packed jars one jar may contribute, at every depth together.
const MAX_NESTED_JARS: usize = 512;

/// Which metadata file the host's loader reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModMetadataFile {
    /// `META-INF/mods.toml`: Forge, and NeoForge before Minecraft 1.20.5.
    ModsToml,
    /// `META-INF/neoforge.mods.toml`: NeoForge from Minecraft 1.20.5 on.
    NeoForgeModsToml,
}

impl ModMetadataFile {
    const fn entry(self) -> &'static str {
        match self {
            Self::ModsToml => FORGE_METADATA,
            Self::NeoForgeModsToml => NEOFORGE_METADATA,
        }
    }
}

/// What one jar declares, as the host's loader reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeclaredRequirements {
    /// Whether the jar, or a jar packed inside it, carries metadata the loader
    /// reads. A jar without any declares nothing, so nothing is known about it.
    pub readable: bool,
    /// The mod ids its own metadata declares.
    pub own_ids: Vec<String>,
    /// The mod ids only the jars packed inside it declare.
    pub nested_ids: Vec<String>,
    /// The required mod ids it does not provide itself, leaving out those the
    /// loader and the game provide. Sorted.
    pub requires: Vec<String>,
}

impl DeclaredRequirements {
    /// Every mod id the jar provides, its own first.
    pub fn provided(&self) -> impl Iterator<Item = &str> {
        self.own_ids
            .iter()
            .chain(&self.nested_ids)
            .map(String::as_str)
    }
}

/// Reads what the jar at `jar` declares and requires on `side`.
///
/// Reads only metadata and packed jars, so it blocks on the file but never
/// writes anything.
#[must_use]
pub fn declared_requirements(
    jar: &Path,
    file: ModMetadataFile,
    side: PackSide,
) -> DeclaredRequirements {
    let archive = match PackArchive::open(jar, requirement_limits()) {
        Ok(archive) => archive,
        Err(error) => {
            debug!(path = %jar.display(), %error, "jar not readable for requirements");
            return DeclaredRequirements::default();
        }
    };
    let mut reading = Reading {
        file,
        side,
        nested_jars: 0,
        own: BTreeSet::new(),
        nested: BTreeSet::new(),
        requires: BTreeSet::new(),
        readable: false,
        unusable: false,
    };
    reading.read(archive, 0);
    let Reading {
        own,
        nested,
        requires,
        readable,
        unusable,
        ..
    } = reading;
    let requires = requires
        .into_iter()
        .filter(|id| !own.contains(id) && !nested.contains(id))
        .filter(|id| !BUILT_IN_MOD_IDS.contains(&id.as_str()))
        .collect();
    let nested_ids = nested.difference(&own).cloned().collect();
    DeclaredRequirements {
        readable: readable && !unusable,
        own_ids: own.into_iter().collect(),
        nested_ids,
        requires,
    }
}

/// What reading one jar may cost.
///
/// A packed jar is read whole into memory before it is opened, so an entry may
/// be larger than a metadata file; the total still bounds every read of one
/// archive together.
fn requirement_limits() -> ExtractionLimits {
    ExtractionLimits {
        max_entries: 200_000,
        max_total_bytes: 128 * 1024 * 1024,
        max_entry_bytes: 32 * 1024 * 1024,
        max_manifest_bytes: 32 * 1024 * 1024,
        ..ExtractionLimits::default()
    }
}

struct Reading {
    file: ModMetadataFile,
    side: PackSide,
    nested_jars: usize,
    own: BTreeSet<String>,
    nested: BTreeSet<String>,
    requires: BTreeSet<String>,
    readable: bool,
    /// Whether some jar carries the loader's metadata file but it declares no
    /// usable mod id, so what that jar requires is not known.
    unusable: bool,
}

impl Reading {
    fn read(&mut self, mut archive: PackArchive, depth: usize) {
        let label = archive.path().to_path_buf();
        if let Some(metadata) = read_small(&mut archive, self.file.entry()) {
            let (ids, requires) = parse_metadata(&metadata, self.side);
            if ids.is_empty() {
                self.unusable = true;
            } else {
                self.readable = true;
            }
            if depth == 0 {
                self.own.extend(ids);
            } else {
                self.nested.extend(ids);
            }
            self.requires.extend(requires);
        }
        if depth >= MAX_NESTING_DEPTH {
            return;
        }
        let Some(listing) = read_small(&mut archive, JAR_IN_JAR_METADATA) else {
            return;
        };
        for path in nested_jar_paths(&listing) {
            if self.nested_jars >= MAX_NESTED_JARS {
                debug!(path = %label.display(), "too many packed jars to read them all");
                return;
            }
            self.nested_jars += 1;
            let bytes = match archive.read_root_entry(&path) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => continue,
                Err(error) => {
                    debug!(path = %label.display(), entry = path, %error, "packed jar not readable");
                    continue;
                }
            };
            let inner_label = PathBuf::from(format!("{}!/{path}", label.display()));
            match PackArchive::open_in_memory(&inner_label, bytes, requirement_limits()) {
                Ok(inner) => self.read(inner, depth + 1),
                Err(error) => {
                    debug!(path = %inner_label.display(), %error, "packed jar not readable");
                }
            }
        }
    }
}

/// Reads a metadata entry that is small enough to parse.
///
/// `None` when the jar has no such entry. An entry that is there but cannot be
/// read, or is too large, is returned empty, so it parses to nothing and counts
/// as present but unusable.
fn read_small(archive: &mut PackArchive, entry: &str) -> Option<Vec<u8>> {
    match archive.read_root_entry(entry) {
        Ok(Some(bytes)) if bytes.len() <= MAX_METADATA_BYTES => Some(bytes),
        Ok(Some(_)) => Some(Vec::new()),
        Ok(None) => None,
        Err(error) => {
            debug!(path = %archive.path().display(), entry, %error, "jar metadata not readable");
            Some(Vec::new())
        }
    }
}

/// The paths a jar-in-jar listing names.
fn nested_jar_paths(bytes: &[u8]) -> Vec<String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let Ok(listing) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    listing
        .get("jars")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|jar| jar.get("path")?.as_str().map(ToOwned::to_owned))
        .collect()
}

/// The mod ids a `mods.toml` declares, and those its mods require on `side`.
///
/// A dependency's `type` decides, in any letter case. A file without one uses
/// the older `mandatory` flag, and a dependency with neither is required, which
/// is the loader's own default. Only a mod's own dependency list counts.
fn parse_metadata(bytes: &[u8], side: PackSide) -> (BTreeSet<String>, BTreeSet<String>) {
    let Some(document) = std::str::from_utf8(bytes)
        .ok()
        .map(|text| text.strip_prefix('\u{feff}').unwrap_or(text))
        .and_then(|text| text.parse::<toml::Table>().ok())
    else {
        return (BTreeSet::new(), BTreeSet::new());
    };
    let ids: BTreeSet<String> = document
        .get("mods")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|table| table.get("modId")?.as_str())
        .filter(|id| is_plausible_mod_id(id))
        .map(ToOwned::to_owned)
        .collect();
    let requires = document
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter(|(owner, _)| ids.contains(owner.as_str()))
        .filter_map(|(_, list)| list.as_array())
        .flatten()
        .filter_map(toml::Value::as_table)
        .filter(|dependency| is_required(dependency) && applies_on(dependency, side))
        .filter_map(|dependency| dependency.get("modId")?.as_str())
        .filter(|id| is_plausible_mod_id(id))
        .map(ToOwned::to_owned)
        .collect();
    (ids, requires)
}

fn is_required(dependency: &toml::Table) -> bool {
    match dependency.get("type").and_then(toml::Value::as_str) {
        Some(kind) => kind.eq_ignore_ascii_case("required"),
        None => dependency
            .get("mandatory")
            .and_then(toml::Value::as_bool)
            .unwrap_or(true),
    }
}

/// Whether a dependency holds on `side`. A value the loader would not know is
/// read as both sides, so a requirement is never dropped by a guess.
fn applies_on(dependency: &toml::Table, side: PackSide) -> bool {
    match dependency.get("side").and_then(toml::Value::as_str) {
        Some(value) if value.eq_ignore_ascii_case("client") => side == PackSide::Client,
        Some(value) if value.eq_ignore_ascii_case("server") => side == PackSide::Server,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use std::io::Write;

    use super::*;

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, body) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .expect("entry");
            zip.write_all(body).expect("write");
        }
        zip.finish().expect("finish").into_inner()
    }

    fn declared(
        entries: &[(&str, &[u8])],
        file: ModMetadataFile,
        side: PackSide,
    ) -> DeclaredRequirements {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("a.jar");
        std::fs::write(&path, zip_bytes(entries)).expect("write jar");
        declared_requirements(&path, file, side)
    }

    fn neoforge(toml: &str) -> DeclaredRequirements {
        declared(
            &[(NEOFORGE_METADATA, toml.as_bytes())],
            ModMetadataFile::NeoForgeModsToml,
            PackSide::Client,
        )
    }

    const RIBBITS: &str = r#"
modLoader = "javafml"
[[mods]]
modId = "ribbits"
[[dependencies.ribbits]]
modId = "neoforge"
type = "required"
[[dependencies.ribbits]]
modId = "minecraft"
type = "required"
[[dependencies.ribbits]]
modId = "geckolib"
type = "REQUIRED"
[[dependencies.ribbits]]
modId = "jei"
type = "optional"
[[dependencies.ribbits]]
modId = "sodium"
type = "incompatible"
"#;

    #[test]
    fn a_required_dependency_is_read_in_any_letter_case_and_built_ins_are_left_out() {
        let declared = neoforge(RIBBITS);
        assert!(declared.readable);
        assert_eq!(declared.own_ids, ["ribbits"]);
        assert_eq!(declared.requires, ["geckolib"]);
    }

    #[test]
    fn the_older_mandatory_flag_decides_when_there_is_no_type_and_neither_means_required() {
        let declared = neoforge(
            r#"
[[mods]]
modId = "a"
[[dependencies.a]]
modId = "kept"
mandatory = true
[[dependencies.a]]
modId = "dropped"
mandatory = false
[[dependencies.a]]
modId = "defaulted"
"#,
        );
        assert_eq!(declared.requires, ["defaulted", "kept"]);
    }

    #[test]
    fn a_dependency_for_the_other_side_does_not_hold_here() {
        let toml = r#"
[[mods]]
modId = "a"
[[dependencies.a]]
modId = "client_lib"
type = "required"
side = "CLIENT"
[[dependencies.a]]
modId = "server_lib"
type = "required"
side = "SERVER"
[[dependencies.a]]
modId = "both_lib"
type = "required"
side = "BOTH"
"#;
        let client = neoforge(toml);
        let server = declared(
            &[(NEOFORGE_METADATA, toml.as_bytes())],
            ModMetadataFile::NeoForgeModsToml,
            PackSide::Server,
        );
        assert_eq!(client.requires, ["both_lib", "client_lib"]);
        assert_eq!(server.requires, ["both_lib", "server_lib"]);
    }

    #[test]
    fn only_a_mods_own_dependency_list_counts() {
        let declared = neoforge(
            r#"
[[mods]]
modId = "a"
[[dependencies.someone_else]]
modId = "lib"
type = "required"
"#,
        );
        assert!(declared.requires.is_empty());
    }

    #[test]
    fn the_host_loaders_file_is_the_one_read() {
        let entries: &[(&str, &[u8])] = &[
            (FORGE_METADATA, b"[[mods]]\nmodId=\"forge_side\"\n"),
            (NEOFORGE_METADATA, b"[[mods]]\nmodId=\"neo_side\"\n"),
        ];
        let forge = declared(entries, ModMetadataFile::ModsToml, PackSide::Client);
        let neo = declared(entries, ModMetadataFile::NeoForgeModsToml, PackSide::Client);
        assert_eq!(forge.own_ids, ["forge_side"]);
        assert_eq!(neo.own_ids, ["neo_side"]);
    }

    #[test]
    fn a_jar_without_the_loaders_metadata_is_not_readable() {
        let declared = declared(
            &[(
                "fabric.mod.json",
                br#"{"id":"croptopia","depends":{"fabric-api":"*"}}"#,
            )],
            ModMetadataFile::NeoForgeModsToml,
            PackSide::Client,
        );
        assert_eq!(declared, DeclaredRequirements::default());
    }

    #[test]
    fn a_file_that_is_not_an_archive_declares_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("a.jar");
        std::fs::write(&path, b"jar").expect("write");
        assert_eq!(
            declared_requirements(&path, ModMetadataFile::ModsToml, PackSide::Client),
            DeclaredRequirements::default()
        );
    }

    fn jar_in_jar(paths: &[&str]) -> Vec<u8> {
        let jars: Vec<String> = paths
            .iter()
            .map(|path| format!(r#"{{"path":"{path}"}}"#))
            .collect();
        format!(r#"{{"jars":[{}]}}"#, jars.join(",")).into_bytes()
    }

    #[test]
    fn a_packed_jar_provides_its_mods_and_brings_its_requirements() {
        let inner = zip_bytes(&[(
            NEOFORGE_METADATA,
            b"[[mods]]\nmodId=\"apollib\"\n[[dependencies.apollib]]\nmodId=\"deep_lib\"\n[[dependencies.apollib]]\nmodId=\"lithostitched\"\n",
        )]);
        let declared = declared(
            &[
                (
                    NEOFORGE_METADATA,
                    b"[[mods]]\nmodId=\"lithostitched\"\n[[dependencies.lithostitched]]\nmodId=\"apollib\"\n",
                ),
                (JAR_IN_JAR_METADATA, &jar_in_jar(&["META-INF/jarjar/apollib.jar"])),
                ("META-INF/jarjar/apollib.jar", &inner),
            ],
            ModMetadataFile::NeoForgeModsToml,
            PackSide::Client,
        );
        assert_eq!(declared.own_ids, ["lithostitched"]);
        assert_eq!(declared.nested_ids, ["apollib"]);
        assert_eq!(declared.requires, ["deep_lib"]);
    }

    #[test]
    fn a_jar_that_only_packs_mods_is_readable_through_them() {
        let inner = zip_bytes(&[(NEOFORGE_METADATA, b"[[mods]]\nmodId=\"kotlinforforge\"\n")]);
        let declared = declared(
            &[
                (
                    JAR_IN_JAR_METADATA,
                    &jar_in_jar(&["META-INF/jarjar/kff.jar"]),
                ),
                ("META-INF/jarjar/kff.jar", &inner),
            ],
            ModMetadataFile::NeoForgeModsToml,
            PackSide::Client,
        );
        assert!(declared.readable);
        assert!(declared.own_ids.is_empty());
        assert_eq!(declared.nested_ids, ["kotlinforforge"]);
    }

    #[test]
    fn packed_jars_are_followed_only_to_a_bounded_depth() {
        let mut jar = zip_bytes(&[(NEOFORGE_METADATA, b"[[mods]]\nmodId=\"deepest\"\n")]);
        for level in 0..=MAX_NESTING_DEPTH {
            let id = format!("[[mods]]\nmodId=\"level{level}\"\n");
            jar = zip_bytes(&[
                (NEOFORGE_METADATA, id.as_bytes()),
                (
                    JAR_IN_JAR_METADATA,
                    &jar_in_jar(&["META-INF/jarjar/inner.jar"]),
                ),
                ("META-INF/jarjar/inner.jar", &jar),
            ]);
        }
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("a.jar");
        std::fs::write(&path, jar).expect("write jar");
        let declared =
            declared_requirements(&path, ModMetadataFile::NeoForgeModsToml, PackSide::Client);
        assert!(!declared.provided().any(|id| id == "deepest"));
        assert_eq!(declared.provided().count(), MAX_NESTING_DEPTH + 1);
    }

    #[test]
    fn a_listed_jar_that_is_missing_or_broken_is_skipped() {
        let declared = declared(
            &[
                (NEOFORGE_METADATA, b"[[mods]]\nmodId=\"outer\"\n"),
                (
                    JAR_IN_JAR_METADATA,
                    &jar_in_jar(&[
                        "META-INF/jarjar/gone.jar",
                        "META-INF/jarjar/broken.jar",
                        "../escape.jar",
                    ]),
                ),
                ("META-INF/jarjar/broken.jar", b"not a zip"),
            ],
            ModMetadataFile::NeoForgeModsToml,
            PackSide::Client,
        );
        assert_eq!(declared.own_ids, ["outer"]);
        assert!(declared.nested_ids.is_empty());
    }

    #[test]
    fn a_jar_whose_own_metadata_is_unusable_is_not_readable_through_a_packed_jar() {
        let inner = zip_bytes(&[(NEOFORGE_METADATA, b"[[mods]]\nmodId=\"library\"\n")]);
        for broken in [
            &b"[[mods"[..],
            b"[[mods]]\nmodId=\"${mod_id}\"\n",
            b"\xff\xfe",
        ] {
            let declared = declared(
                &[
                    (NEOFORGE_METADATA, broken),
                    (
                        JAR_IN_JAR_METADATA,
                        &jar_in_jar(&["META-INF/jarjar/library.jar"]),
                    ),
                    ("META-INF/jarjar/library.jar", &inner),
                ],
                ModMetadataFile::NeoForgeModsToml,
                PackSide::Client,
            );
            assert!(!declared.readable, "{broken:?}");
            // What it packs is still there for the jars that require it.
            assert_eq!(declared.nested_ids, ["library"]);
        }
    }

    #[test]
    fn oversized_metadata_is_not_parsed() {
        let padding = "#".repeat(MAX_METADATA_BYTES + 1);
        let toml = format!("[[mods]]\nmodId=\"a\"\n{padding}\n");
        assert!(!neoforge(&toml).readable);
    }
}
