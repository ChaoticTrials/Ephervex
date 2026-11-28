//! Reading a Prism-compatible instance export (`mmc-pack.json`).
//!
//! Prism Launcher, MultiMC, and the launchers derived from them export an
//! instance as a ZIP holding the component list (`mmc-pack.json`), the
//! instance's settings (`instance.cfg`), and the game directory (`.minecraft/`,
//! or `minecraft/` in older exports), usually under one wrapper directory named
//! after the instance. This module reads the component list and nothing else of
//! the launcher's own state.
//!
//! # What an instance export does and does not say
//!
//! The component list names the exact Minecraft version and, when the instance
//! has one, the exact Forge or NeoForge build. It declares no files: the mods
//! are the jars sitting in the game directory, so the game directory is the
//! pack's one override layer and every mod it ships is a shipped mod with no
//! provider identity. Nothing needs a credential or the network.
//!
//! # The game directory is a client layer
//!
//! An export is a copy of one client's game directory, with its settings,
//! worlds, and logs. It says nothing about what a server needs, so the layer is
//! client-scoped: it is applied to the instance in place and is not duplicated
//! into the retained source.
//!
//! # What is imported from the instance's settings
//!
//! Only the instance's name. Its Java path, launch commands, memory, and window
//! settings are the exporting machine's choices, and a Java path or a command
//! from an untrusted archive is never run.
//!
//! # What is refused, and why refusal is the right answer
//!
//! A manifest revision newer than this build reads, a missing Minecraft
//! version, a component listed twice, both Forge and NeoForge, an unsupported
//! loader, and any component the user selected that is not the game or a
//! supported loader: a library override, a custom patch, or a jar mod. Each is
//! a hard failure rather than a repair, because an instance imported without
//! the component it was built around reproduces something else.
//!
//! Components a launcher adds only to satisfy another component (`dependencyOnly`),
//! such as the LWJGL version it derives from the game version, are not selections
//! and are skipped. A component the user turned off (`disabled`) is not part of
//! the launch and is skipped too.

use ephervex_model::{ImportSourceKind, LoaderKind, LoaderSelection};
use serde::Deserialize;
use tracing::debug;

use crate::archive::PackArchive;
use crate::detect::{INSTANCE_CONFIG, PRISM_PACK};
use crate::error::{PackError, PackResult};
use crate::recipe::{
    OverrideLayer, OverrideScope, PackRecipe, ProviderRecipeMetadata, RECIPE_VERSION,
};

/// The `formatVersion` of the component list this build implements.
pub const SUPPORTED_FORMAT_VERSION: u64 = 1;

/// The component that selects the Minecraft version.
const MINECRAFT: &str = "net.minecraft";

/// The components that select a loader this build can install.
const SUPPORTED_LOADERS: &[(&str, LoaderKind)] = &[
    ("net.minecraftforge", LoaderKind::Forge),
    ("net.neoforged", LoaderKind::NeoForge),
];

/// The components that select a loader this build cannot install, by the name a
/// user knows the loader under.
const UNSUPPORTED_LOADERS: &[(&str, &str)] = &[
    ("net.fabricmc.fabric-loader", "Fabric"),
    ("net.fabricmc.intermediary", "Fabric"),
    ("org.quiltmc.quilt-loader", "Quilt"),
    ("org.quiltmc.hashed", "Quilt"),
    ("com.mumfrey.liteloader", "LiteLoader"),
];

/// The game directory names an export uses, in the order a launcher prefers
/// them: Prism and MultiMC run from `.minecraft` only when `minecraft` is
/// absent, so the plain name wins when an export carries both.
///
/// Exports zipped on a case-insensitive filesystem may capitalize the name.
const GAME_DIRECTORIES: &[&str] = &["minecraft", ".minecraft", "Minecraft", ".Minecraft"];

/// The directory holding a component's own version file. A launcher writes one
/// there when a component is customized, and it replaces the stock version.
const CUSTOM_COMPONENTS: &str = "patches";

/// What a parsed instance export produced, before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedInstance {
    /// The normalized recipe. Its `files` are empty: the mods are shipped in
    /// the game directory layer.
    pub recipe: PackRecipe,
    /// The component list exactly as it was in the archive, so Ephervex
    /// retains it byte for byte.
    pub manifest: Vec<u8>,
}

/// Reads and validates the `mmc-pack.json` inside an open archive.
pub fn read(archive: &mut PackArchive) -> PackResult<ParsedInstance> {
    let manifest = archive.read_manifest(PRISM_PACK)?;
    let settings = archive.read_optional_manifest(INSTANCE_CONFIG)?;
    let archive_name = archive.file_name().map(ToOwned::to_owned);
    let customized: Vec<String> = archive
        .layer_file_names(CUSTOM_COMPONENTS, "")
        .iter()
        .filter_map(|name| name.strip_suffix(".json").map(ToOwned::to_owned))
        .collect();
    let mut parsed = parse(&manifest, settings.as_deref(), &customized, archive_name)?;
    // The archive decides which of the game directory's names it uses. An
    // export of an instance that never ran carries none.
    if let Some(directory) = GAME_DIRECTORIES
        .iter()
        .find(|directory| archive.contains_layer(directory))
    {
        parsed.recipe.override_layers.push(OverrideLayer {
            scope: OverrideScope::Client,
            archive_prefix: (*directory).to_owned(),
            retained_at: None,
            files: 0,
            auxiliary_entries: Vec::new(),
        });
    }
    Ok(parsed)
}

/// Parses the component list and the instance settings themselves.
///
/// Split out from [`read`] so validation is testable without building an
/// archive around it. `customized` names the components the archive carries a
/// version file of its own for. The recipe it returns has no override layer:
/// whether the archive carries a game directory is the archive's to say.
pub fn parse(
    manifest: &[u8],
    settings: Option<&[u8]>,
    customized: &[String],
    archive_name: Option<String>,
) -> PackResult<ParsedInstance> {
    let raw: RawPack =
        serde_json::from_slice(manifest).map_err(|source| PackError::ManifestInvalid {
            entry: PRISM_PACK.to_owned(),
            source,
        })?;
    if raw.format_version > SUPPORTED_FORMAT_VERSION {
        return Err(PackError::ManifestUnsupportedVersion {
            entry: PRISM_PACK,
            found: raw.format_version,
            supported: SUPPORTED_FORMAT_VERSION,
        });
    }

    let (minecraft_version, loader) = resolve_components(&raw.components, customized)?;
    let recipe = PackRecipe {
        recipe_version: RECIPE_VERSION,
        source_kind: ImportSourceKind::PrismExport,
        original_name: settings
            .and_then(instance_name)
            .or_else(|| archive_name.clone())
            .unwrap_or_else(|| "Prism instance".to_owned()),
        original_version: None,
        author: None,
        summary: None,
        archive_name,
        minecraft_version,
        loader,
        files: Vec::new(),
        override_layers: Vec::new(),
        provider_metadata: ProviderRecipeMetadata::new(ImportSourceKind::PrismExport, None),
    };

    debug!(
        pack = %recipe.original_name,
        minecraft = %recipe.minecraft_version,
        loader = %recipe.loader,
        "parsed a Prism instance export"
    );
    Ok(ParsedInstance {
        recipe,
        manifest: manifest.to_vec(),
    })
}

/// Maps the component list onto the exact game version and loader it selects.
fn resolve_components(
    components: &[RawComponent],
    customized: &[String],
) -> PackResult<(String, LoaderSelection)> {
    // A loader this build cannot install is named before anything else is
    // looked at, so the refusal says what the instance is built around rather
    // than the first library it happens to list.
    for component in components.iter().filter(|component| !component.disabled) {
        let uid = component.uid.trim();
        if let Some((_, name)) = UNSUPPORTED_LOADERS.iter().find(|(known, _)| *known == uid) {
            return Err(PackError::LoaderUnsupported {
                loader: (*name).to_owned(),
            });
        }
    }

    // A customized component runs the archive's own libraries, main class, or
    // arguments, none of which are reproduced, so installing the stock version
    // would be a different game.
    for component in components.iter().filter(|component| !component.disabled) {
        let uid = component.uid.trim();
        if customized.iter().any(|name| name == uid) {
            return Err(PackError::ComponentCustomized {
                component: uid.to_owned(),
            });
        }
    }

    let mut minecraft: Option<String> = None;
    let mut loaders: Vec<(&'static str, LoaderKind, String)> = Vec::new();
    for component in components.iter().filter(|component| !component.disabled) {
        let uid = component.uid.trim();
        let version = component
            .version
            .as_deref()
            .map(str::trim)
            .filter(|version| !version.is_empty());

        if uid == MINECRAFT {
            if minecraft.is_some() {
                return Err(PackError::ComponentDuplicated {
                    component: uid.to_owned(),
                });
            }
            minecraft = Some(
                version
                    .ok_or(PackError::MinecraftDependencyMissing)?
                    .to_owned(),
            );
        } else if let Some((name, kind)) = SUPPORTED_LOADERS
            .iter()
            .find(|(known, _)| *known == uid)
            .copied()
        {
            if loaders.iter().any(|(existing, ..)| *existing == name) {
                return Err(PackError::ComponentDuplicated {
                    component: uid.to_owned(),
                });
            }
            // A loader with no build is not one that can be installed exactly.
            let version = version.ok_or_else(|| PackError::LoaderUnsupported {
                loader: uid.to_owned(),
            })?;
            loaders.push((name, kind, version.to_owned()));
        } else if !component.dependency_only {
            return Err(PackError::ComponentUnsupported {
                component: uid.to_owned(),
            });
        }
    }

    let minecraft = minecraft.ok_or(PackError::MinecraftDependencyMissing)?;
    let loader = match loaders.as_slice() {
        [] => LoaderSelection::vanilla(),
        [(_, kind, version)] => LoaderSelection::exact(*kind, version),
        [(first, ..), (second, ..), ..] => {
            return Err(PackError::LoaderAmbiguous {
                first: (*first).to_owned(),
                second: (*second).to_owned(),
            });
        }
    };
    Ok((minecraft, loader))
}

/// The instance's name from its `instance.cfg`, which is `key=value` lines and
/// may be written with section headers, a byte order mark, and quoted values.
///
/// Only the general section (or lines before any header) can name the instance.
fn instance_name(settings: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(settings);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut in_general = true;
    for line in text.lines().map(str::trim) {
        if let Some(section) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            in_general = section.trim().eq_ignore_ascii_case("General");
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !in_general || key.trim() != "name" {
            continue;
        }
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or(value)
            .trim();
        return (!value.is_empty()).then(|| value.to_owned());
    }
    None
}

/// `mmc-pack.json` as the instance export defines it.
///
/// Only the members this launcher reads are declared. `formatVersion` has no
/// default: it is what makes the document a component list rather than any other
/// file with this name.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPack {
    format_version: u64,
    #[serde(default)]
    components: Vec<RawComponent>,
}

/// One entry of the component list.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawComponent {
    uid: String,
    /// The version the instance pinned. `cachedVersion` is only what the
    /// launcher last saw, and is never read.
    #[serde(default)]
    version: Option<String>,
    /// Added by the launcher to satisfy another component, not selected.
    #[serde(default)]
    dependency_only: bool,
    #[serde(default)]
    disabled: bool,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn components(entries: &str) -> Vec<u8> {
        format!(r#"{{"formatVersion":1,"components":[{entries}]}}"#).into_bytes()
    }

    fn minecraft(version: &str) -> String {
        format!(r#"{{"uid":"net.minecraft","version":"{version}","important":true}}"#)
    }

    fn parse(
        manifest: &[u8],
        settings: Option<&[u8]>,
        archive_name: Option<String>,
    ) -> PackResult<ParsedInstance> {
        super::parse(manifest, settings, &[], archive_name)
    }

    fn parsed(entries: &str) -> PackResult<ParsedInstance> {
        parse(&components(entries), None, Some("Repro.zip".to_owned()))
    }

    #[test]
    fn an_instance_with_neoforge_pins_the_game_and_the_loader_build() {
        let instance = parsed(&format!(
            r#"{},{{"uid":"net.neoforged","version":"21.1.250","cachedVersion":"21.1.1"}}"#,
            minecraft("1.21.1")
        ))
        .unwrap();

        assert_eq!(instance.recipe.minecraft_version, "1.21.1");
        assert_eq!(
            instance.recipe.loader,
            LoaderSelection::exact(LoaderKind::NeoForge, "21.1.250")
        );
        assert_eq!(instance.recipe.source_kind, ImportSourceKind::PrismExport);
        assert!(instance.recipe.files.is_empty());
    }

    #[test]
    fn an_instance_with_forge_keeps_the_build_the_instance_pins() {
        let instance = parsed(&format!(
            r#"{},{{"uid":"net.minecraftforge","version":"47.4.10"}}"#,
            minecraft("1.20.1")
        ))
        .unwrap();
        assert_eq!(
            instance.recipe.loader,
            LoaderSelection::exact(LoaderKind::Forge, "47.4.10")
        );
    }

    #[test]
    fn an_instance_without_a_loader_is_vanilla() {
        let instance = parsed(&minecraft("1.21.1")).unwrap();
        assert_eq!(instance.recipe.loader, LoaderSelection::vanilla());
    }

    #[test]
    fn the_pinned_version_is_used_and_the_cached_one_never_is() {
        let error = parsed(r#"{"uid":"net.minecraft","cachedVersion":"1.21.1"}"#)
            .expect_err("a cached version is not a pin");
        assert!(matches!(error, PackError::MinecraftDependencyMissing));
    }

    #[test]
    fn an_instance_with_no_game_version_is_refused() {
        assert!(matches!(
            parsed("").expect_err("no game"),
            PackError::MinecraftDependencyMissing
        ));
    }

    #[test]
    fn a_loader_this_build_cannot_install_is_refused_by_name() {
        for (uid, name) in [
            ("net.fabricmc.fabric-loader", "Fabric"),
            ("org.quiltmc.quilt-loader", "Quilt"),
            ("com.mumfrey.liteloader", "LiteLoader"),
        ] {
            let error = parsed(&format!(
                r#"{},{{"uid":"org.lwjgl3","version":"3.3.3","dependencyOnly":true}},{{"uid":"{uid}","version":"0.16.0"}}"#,
                minecraft("1.21.1")
            ))
            .expect_err(uid);
            assert!(
                matches!(&error, PackError::LoaderUnsupported { loader } if loader == name),
                "{uid} was refused with {error:?}"
            );
        }
    }

    #[test]
    fn components_a_launcher_added_for_another_component_are_not_selections() {
        let instance = parsed(&format!(
            r#"{},{{"uid":"org.lwjgl3","version":"3.3.3","dependencyOnly":true,"cachedVolatile":true}}"#,
            minecraft("1.21.1")
        ))
        .unwrap();
        assert_eq!(instance.recipe.minecraft_version, "1.21.1");
    }

    #[test]
    fn a_component_the_user_selected_and_this_build_does_not_reproduce_is_refused() {
        for uid in ["org.lwjgl3", "custom.jarmod", "net.minecraft.fix"] {
            let error = parsed(&format!(
                r#"{},{{"uid":"{uid}","version":"1"}}"#,
                minecraft("1.21.1")
            ))
            .expect_err(uid);
            assert!(
                matches!(&error, PackError::ComponentUnsupported { component } if component == uid),
                "{uid} was refused with {error:?}"
            );
        }
    }

    #[test]
    fn a_component_the_user_turned_off_is_not_part_of_the_instance() {
        let instance = parsed(&format!(
            r#"{},{{"uid":"net.neoforged","version":"21.1.250","disabled":true}},{{"uid":"custom.jarmod","disabled":true}}"#,
            minecraft("1.21.1")
        ))
        .unwrap();
        assert_eq!(instance.recipe.loader, LoaderSelection::vanilla());
    }

    #[test]
    fn a_component_with_a_version_file_of_its_own_is_refused_rather_than_installed_as_stock() {
        for uid in ["net.minecraft", "net.minecraftforge"] {
            let error = super::parse(
                &components(&format!(
                    r#"{},{{"uid":"net.minecraftforge","version":"47.4.10"}}"#,
                    minecraft("1.20.1")
                )),
                None,
                &[uid.to_owned()],
                None,
            )
            .expect_err(uid);
            assert!(
                matches!(&error, PackError::ComponentCustomized { component } if component == uid),
                "{uid} was refused with {error:?}"
            );
        }

        // A version file for a component the instance does not use changes nothing.
        super::parse(
            &components(&minecraft("1.20.1")),
            None,
            &["net.minecraftforge".to_owned()],
            None,
        )
        .expect("an unused patch is not part of the instance");
    }

    #[test]
    fn a_component_listed_twice_has_no_single_version_to_reproduce() {
        let error = parsed(&format!("{},{}", minecraft("1.21.1"), minecraft("1.20.1")))
            .expect_err("two games");
        assert!(matches!(error, PackError::ComponentDuplicated { .. }));
    }

    #[test]
    fn forge_and_neoforge_together_are_ambiguous() {
        let error = parsed(&format!(
            r#"{},{{"uid":"net.minecraftforge","version":"47.4.10"}},{{"uid":"net.neoforged","version":"21.1.250"}}"#,
            minecraft("1.20.1")
        ))
        .expect_err("two loaders");
        assert!(matches!(error, PackError::LoaderAmbiguous { .. }));
    }

    #[test]
    fn a_loader_without_a_pinned_build_is_refused() {
        let error = parsed(&format!(
            r#"{},{{"uid":"net.neoforged"}}"#,
            minecraft("1.21.1")
        ))
        .expect_err("no build");
        assert!(matches!(error, PackError::LoaderUnsupported { .. }));
    }

    #[test]
    fn a_component_list_newer_than_this_build_reads_is_refused() {
        let error = parse(br#"{"formatVersion":2,"components":[]}"#, None, None)
            .expect_err("newer revision");
        assert!(matches!(
            error,
            PackError::ManifestUnsupportedVersion { found: 2, .. }
        ));
    }

    #[test]
    fn a_document_that_is_not_a_component_list_is_refused() {
        for body in [&b"{}"[..], b"[]", b"not json"] {
            let error = parse(body, None, None).expect_err("not a component list");
            assert!(matches!(error, PackError::ManifestInvalid { .. }));
        }
    }

    #[test]
    fn the_instance_is_named_by_its_settings_then_by_its_archive() {
        let entries = minecraft("1.21.1");
        let named = parse(
            &components(&entries),
            Some(b"[General]\nname=Cavestone Repro\nMaxMemAlloc=6144\n"),
            Some("export.zip".to_owned()),
        )
        .unwrap();
        assert_eq!(named.recipe.original_name, "Cavestone Repro");

        let quoted = parse(&components(&entries), Some(b"name=\"Quoted Name\"\n"), None).unwrap();
        assert_eq!(quoted.recipe.original_name, "Quoted Name");

        for settings in [Some(&b"name=\n"[..]), Some(&b"iconKey=default\n"[..]), None] {
            let unnamed = parse(
                &components(&entries),
                settings,
                Some("export.zip".to_owned()),
            )
            .unwrap();
            assert_eq!(unnamed.recipe.original_name, "export.zip");
        }
    }

    #[test]
    fn only_the_general_section_and_a_byte_order_mark_free_name_decide_the_name() {
        let entries = components(&minecraft("1.21.1"));
        let name = |settings: &[u8]| {
            parse(&entries, Some(settings), None)
                .unwrap()
                .recipe
                .original_name
        };
        assert_eq!(
            name(b"[Other]\nname=Wrong\n[General]\nname=Right\n"),
            "Right"
        );
        assert_eq!(name(b"\xEF\xBB\xBFname=Bom Name\n"), "Bom Name");
        assert_eq!(name(b"[Other]\nname=Wrong\n"), "Prism instance");
    }

    #[test]
    fn the_component_list_is_retained_byte_for_byte() {
        let bytes = components(&minecraft("1.21.1"));
        assert_eq!(parse(&bytes, None, None).unwrap().manifest, bytes);
    }
}
