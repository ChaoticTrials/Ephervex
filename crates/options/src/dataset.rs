//! The generated options compatibility dataset.
//!
//! # What it answers
//!
//! One question, for every registered setting and every Minecraft release
//! Ephervex offers: *what exactly does this release store, and was that ever
//! proven?* Everything else in this crate is downstream of that answer.
//!
//! # Three states, and why the last two are not the same
//!
//! A release's schema names the settings whose representation was proven, and
//! separately the settings that provably did not exist yet. Anything in neither
//! list is **unknown**. Unknown and unsupported both mean "do not write it",
//! but they mean opposite things to a person reading a report: unsupported is a
//! finished answer, unknown is an open question. Collapsing them would turn "we
//! have not analyzed 26.3 yet" into "26.3 has no field of view".
//!
//! # Where it comes from
//!
//! `tools/minecraft-options/update.py` generates it from static analysis of
//! official client JARs. The same document is embedded in the binary as the
//! bundled baseline and published to the remote feed, so a build always
//! understands at least the releases that were verified when it shipped, and a
//! newer feed can extend that without a new build.
//!
//! # A release the dataset does not name yet
//!
//! Consecutive releases almost always store options identically, and when one
//! does not, the damage is small: the game ignores or resets a line it does not
//! understand. A release the dataset does not name therefore borrows the
//! schema of the nearest earlier release it does name. The borrowing is always
//! reported ([`ResolvedRelease::borrowed_from`]), never applies to a release
//! older than the oldest entry, and ends the moment the dataset names the
//! release itself (ADR 0017). The file it produces is in the borrowed release's
//! format, so it carries the borrowed release's data version.
//!
//! # Deduplication
//!
//! Releases point at *schema families* identified by a digest of the family's
//! own content. Releases whose extracted representations are identical share
//! one family; a release whose extraction differs gets its own, whatever its
//! version number suggests. That is what keeps fifty-one releases' worth of two
//! hundred settings to one file rather than fifty-one copies of it.

use std::collections::{BTreeMap, BTreeSet};

use ephervex_minecraft::MinecraftVersionId;
use serde::Deserialize;

use crate::codec::OptionCodec;
use crate::file::VERSION_KEY;

/// The dataset shape this build understands.
///
/// A document declaring a higher version is refused rather than read
/// optimistically: a format change is exactly the case where guessing at the
/// parts that still look familiar produces a wrong `options.txt`.
pub const DATASET_FORMAT_VERSION: u32 = 1;

/// The baseline compiled into the binary.
///
/// Guarantees that a fresh installation with no network and no cache still
/// understands every release that was verified when this build shipped.
const BUNDLED_DATASET: &str = include_str!("../data/minecraft-options.json");

/// The only registry setting that may be stored under the options file's
/// data-version marker key. The marker is written from the release mapping, so
/// no other setting may share its line.
const VERSION_MARKER_SETTING_ID: &str = "version";

/// One stable setting definition retained for current and historical schemas.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RegistrySetting {
    /// The stable id schemas refer to.
    pub id: String,
    /// The persisted key the canonical release uses. Individual releases may
    /// spell it differently; the schema entry carries the spelling that applies.
    pub key: String,
    #[serde(rename = "type")]
    pub value_type: String,
    pub category: Option<String>,
    pub translation_key: Option<String>,
    /// Whether the research considered the setting one a launcher may manage at
    /// all. Advisory: what Ephervex actually offers is decided by its own
    /// preference model, never by this flag.
    pub manageable: bool,
}

/// One release's storage form for one setting: where it is written and how.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Representation {
    /// The `options.txt` key, in this release's own spelling.
    pub key: String,
    pub codec: OptionCodec,
}

/// One deduplicated per-release representation of every canonical setting.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SchemaFamily {
    /// A digest of this family's own expanded content.
    pub id: String,
    /// Canonical setting id to a position in [`OptionsDataset::representations`].
    pub supported: BTreeMap<String, usize>,
    /// Canonical settings that provably did not exist in this release.
    pub unsupported: Vec<String>,
    /// The preset this release applies at startup, when it has one.
    #[serde(default)]
    pub startup_preset: Option<StartupPreset>,
}

/// Which family one Minecraft release uses.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReleaseMapping {
    pub minecraft_version: String,
    pub schema: String,
    /// The data version this release stamps into its own options file.
    ///
    /// The game reads it back to decide which of its historical fixes the rest
    /// of the file still needs, so a file without one is treated as predating
    /// every one of them. `None` where the generator could not read it, which
    /// leaves a file this build creates without the line rather than carrying
    /// a number from a different release.
    #[serde(default)]
    pub data_version: Option<i64>,
}

/// The family one release resolves to, and whether it was borrowed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedRelease<'a> {
    pub schema: &'a SchemaFamily,
    /// The earlier release whose family stands in for this one, or `None` when
    /// the dataset names the release itself.
    pub borrowed_from: Option<&'a str>,
    /// The data version of the release the family belongs to.
    pub data_version: Option<i64>,
}

/// A preset a release applies right after it reads `options.txt`, replacing a
/// fixed group of settings with its own values.
///
/// The game applies whichever preset the file names, or its default when the
/// file names none, so a value written for one of the controlled settings is
/// discarded at the next launch unless the preset setting holds the one value
/// that applies nothing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StartupPreset {
    /// The canonical setting that holds the preset.
    pub setting: String,
    /// The token of that setting under which the preset replaces nothing.
    pub neutral: String,
    /// The canonical settings the other presets replace.
    pub controls: Vec<String>,
}

/// The generated compatibility dataset.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OptionsDataset {
    pub format_version: u32,
    /// Advances whenever the generator produces different content. A remote
    /// document only replaces the bundled baseline when it is *newer*, so a
    /// rolled-back feed cannot quietly downgrade a build.
    pub revision: u32,
    /// The release the canonical setting definitions were taken from.
    pub canonical_minecraft_version: String,
    /// Cumulative stable definitions required by every retained schema.
    pub setting_registry: Vec<RegistrySetting>,
    /// Settings present in [`Self::canonical_minecraft_version`]. Historical
    /// registry entries that disappeared from the current release are absent.
    pub current_canonical_setting_ids: Vec<String>,
    pub representations: Vec<Representation>,
    pub schemas: Vec<SchemaFamily>,
    pub releases: Vec<ReleaseMapping>,
}

/// Why a dataset was refused.
///
/// Every variant is a reason to keep whatever was already active. A dataset is
/// either wholly valid and becomes the answer to every compatibility question,
/// or it is refused; there is no partial adoption, because a half-read document
/// is exactly how a setting gets written through the wrong codec.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DatasetError {
    /// Not a compatibility dataset, or a codec variant this build does not
    /// implement.
    #[error("not a well-formed options compatibility dataset")]
    Malformed {
        #[source]
        source: serde_json::Error,
    },

    /// A document written for a later dataset format.
    #[error("options compatibility format {found} is newer than {DATASET_FORMAT_VERSION}")]
    UnsupportedFormat { found: u32 },

    /// Internally inconsistent: a dangling schema reference, a setting that is
    /// both supported and unsupported, a codec with unusable parameters.
    #[error("the options compatibility dataset is inconsistent: {detail}")]
    Inconsistent { detail: String },
}

impl DatasetError {
    /// The `ephervex-i18n` message id describing this failure to a user.
    #[must_use]
    pub const fn message_id(&self) -> &'static str {
        "error-options-compatibility-invalid"
    }
}

/// Just enough of a document to decide whether this build may read the rest.
#[derive(Debug, Deserialize)]
struct FormatProbe {
    format_version: u32,
}

impl OptionsDataset {
    /// The baseline compiled into this build.
    ///
    /// # Panics
    ///
    /// Never in a shipped binary: the bundled document is generated, validated
    /// by the generator, and checked by this crate's own tests, so a failure
    /// here means the build itself is broken rather than that some input was
    /// bad.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "the bundled dataset is build input, and a broken one must fail loudly rather than leave the launcher with no compatibility knowledge at all"
    )]
    pub fn bundled() -> Self {
        Self::bundled_checked().expect("the bundled options compatibility dataset is valid")
    }

    /// The baseline compiled into this build, reported rather than asserted.
    ///
    /// [`Self::bundled`] is right for the launcher's own use: a build whose
    /// compatibility data does not parse has nothing useful to offer and should
    /// say so at the top of its voice. A health report is the one caller that
    /// needs the opposite -- it exists to *describe* a broken installation, so
    /// it must be able to name this failure instead of becoming it.
    pub fn bundled_checked() -> Result<Self, DatasetError> {
        Self::parse(BUNDLED_DATASET)
    }

    /// Reads and fully validates a document.
    ///
    /// The format check happens first and on its own, so a document from a
    /// future Ephervex is refused with a reason a user can act on rather than
    /// as a wall of deserialization detail.
    pub fn parse(json: &str) -> Result<Self, DatasetError> {
        let probe: FormatProbe =
            serde_json::from_str(json).map_err(|source| DatasetError::Malformed { source })?;
        if probe.format_version > DATASET_FORMAT_VERSION {
            return Err(DatasetError::UnsupportedFormat {
                found: probe.format_version,
            });
        }
        let dataset: Self =
            serde_json::from_str(json).map_err(|source| DatasetError::Malformed { source })?;
        dataset.validate()?;
        Ok(dataset)
    }

    /// The family one release uses, or `None` when the release is not mapped.
    ///
    /// Matching is exact; [`Self::resolve_release`] is the form that falls
    /// back to an earlier release.
    #[must_use]
    pub fn schema_for(&self, minecraft_version: &str) -> Option<&SchemaFamily> {
        let mapping = self
            .releases
            .iter()
            .find(|release| release.minecraft_version == minecraft_version)?;
        self.schemas
            .iter()
            .find(|schema| schema.id == mapping.schema)
    }

    /// The family one release resolves to, borrowed from the nearest earlier
    /// release the dataset names when it does not name this one.
    ///
    /// Only releases written as dotted numbers take part: an identifier in any
    /// other form (a snapshot, a release candidate) has no place in the
    /// ordering and resolves to nothing, as does a release older than every
    /// entry.
    #[must_use]
    pub fn resolve_release(&self, minecraft_version: &str) -> Option<ResolvedRelease<'_>> {
        if let Some(schema) = self.schema_for(minecraft_version) {
            return Some(ResolvedRelease {
                schema,
                borrowed_from: None,
                data_version: self.data_version_for(minecraft_version),
            });
        }
        let target = MinecraftVersionId::parse(minecraft_version);
        if !target.is_recognized() {
            return None;
        }
        let (_, mapping) = self
            .releases
            .iter()
            .map(|release| {
                (
                    MinecraftVersionId::parse(&release.minecraft_version),
                    release,
                )
            })
            .filter(|(id, _)| id.is_recognized() && *id < target)
            .max_by(|(left, _), (right, _)| left.cmp(right))?;
        let schema = self
            .schemas
            .iter()
            .find(|schema| schema.id == mapping.schema)?;
        Some(ResolvedRelease {
            schema,
            borrowed_from: Some(mapping.minecraft_version.as_str()),
            data_version: mapping.data_version,
        })
    }

    /// The data version one release stamps into its own options file, when
    /// the generator could read it.
    ///
    /// Exact only; [`Self::resolve_release`] carries the borrowed release's.
    #[must_use]
    pub fn data_version_for(&self, minecraft_version: &str) -> Option<i64> {
        self.releases
            .iter()
            .find(|release| release.minecraft_version == minecraft_version)?
            .data_version
    }

    /// The representation one family gives one canonical setting.
    #[must_use]
    pub fn representation(&self, schema: &SchemaFamily, setting: &str) -> Option<&Representation> {
        schema
            .supported
            .get(setting)
            .and_then(|position| self.representations.get(*position))
    }

    /// Whether this dataset names a canonical setting at all.
    #[must_use]
    pub fn knows_setting(&self, setting: &str) -> bool {
        self.setting_registry
            .iter()
            .any(|entry| entry.id == setting)
    }

    /// Whether a setting is part of the newest release's canonical set.
    #[must_use]
    pub fn is_current_canonical_setting(&self, setting: &str) -> bool {
        self.current_canonical_setting_ids
            .iter()
            .any(|entry| entry == setting)
    }

    /// The releases this dataset can answer for, in its own order.
    pub fn mapped_releases(&self) -> impl ExactSizeIterator<Item = &str> {
        self.releases
            .iter()
            .map(|release| release.minecraft_version.as_str())
    }

    fn validate(&self) -> Result<(), DatasetError> {
        let inconsistent = |detail: String| DatasetError::Inconsistent { detail };

        if self.revision == 0 {
            return Err(inconsistent(
                "revision 0 is not a published revision".to_owned(),
            ));
        }

        let ids = self.validated_setting_ids()?;

        for representation in &self.representations {
            if !crate::file::is_valid_key(&representation.key) {
                return Err(inconsistent(format!(
                    "`{}` is not usable as an options.txt key",
                    representation.key.escape_debug()
                )));
            }
            if !representation.codec.is_well_formed() {
                return Err(inconsistent(format!(
                    "the {} codec for `{}` has unusable parameters",
                    representation.codec, representation.key
                )));
            }
        }

        let mut families = BTreeSet::new();
        for schema in &self.schemas {
            if !families.insert(schema.id.as_str()) {
                return Err(inconsistent(format!(
                    "schema `{}` is declared twice",
                    schema.id
                )));
            }
            let mut writers: BTreeMap<&str, &str> = BTreeMap::new();
            for (setting, position) in &schema.supported {
                if !ids.contains(setting.as_str()) {
                    return Err(inconsistent(format!(
                        "schema `{}` names unknown setting `{setting}`",
                        schema.id
                    )));
                }
                let Some(representation) = self.representations.get(*position) else {
                    return Err(inconsistent(format!(
                        "schema `{}` points past the representation table",
                        schema.id
                    )));
                };
                let key = representation.key.as_str();
                if key == VERSION_KEY && setting != VERSION_MARKER_SETTING_ID {
                    return Err(inconsistent(format!(
                        "schema `{}` stores `{setting}` under the reserved `{VERSION_KEY}` key",
                        schema.id
                    )));
                }
                if let Some(other) = writers.insert(key, setting) {
                    return Err(inconsistent(format!(
                        "schema `{}` stores both `{other}` and `{setting}` under the key `{}`",
                        schema.id,
                        key.escape_debug()
                    )));
                }
            }
            if let Some(preset) = &schema.startup_preset {
                self.check_startup_preset(schema, preset, &ids)?;
            }
            for setting in &schema.unsupported {
                if !ids.contains(setting.as_str()) {
                    return Err(inconsistent(format!(
                        "schema `{}` names unknown unsupported setting `{setting}`",
                        schema.id
                    )));
                }
                if schema.supported.contains_key(setting) {
                    return Err(inconsistent(format!(
                        "schema `{}` calls `{setting}` both supported and unsupported",
                        schema.id
                    )));
                }
            }
        }

        let mut versions = BTreeSet::new();
        for release in &self.releases {
            if !versions.insert(release.minecraft_version.as_str()) {
                return Err(inconsistent(format!(
                    "release `{}` is mapped twice",
                    release.minecraft_version
                )));
            }
            if !families.contains(release.schema.as_str()) {
                return Err(inconsistent(format!(
                    "release `{}` names unknown schema `{}`",
                    release.minecraft_version, release.schema
                )));
            }
            self.check_marker_support(release)?;
        }
        if !versions.contains(self.canonical_minecraft_version.as_str()) {
            return Err(inconsistent(
                "the canonical release is not itself mapped".to_owned(),
            ));
        }
        Ok(())
    }

    /// A startup preset must name a setting the family writes, a neutral token
    /// that setting enumerates, and controlled settings the registry defines.
    fn check_startup_preset(
        &self,
        schema: &SchemaFamily,
        preset: &StartupPreset,
        ids: &BTreeSet<&str>,
    ) -> Result<(), DatasetError> {
        let inconsistent = |detail: String| DatasetError::Inconsistent {
            detail: format!("schema `{}` has a startup preset that {detail}", schema.id),
        };
        let neutral_is_enumerated =
            self.representation(schema, &preset.setting)
                .is_some_and(|representation| {
                    matches!(
                        &representation.codec,
                        OptionCodec::EnumToken { tokens, .. } if tokens.contains(&preset.neutral)
                    )
                });
        if !neutral_is_enumerated {
            return Err(inconsistent(
                "names a setting the family does not write as an enumeration containing its neutral token"
                    .to_owned(),
            ));
        }
        let distinct: BTreeSet<&str> = preset.controls.iter().map(String::as_str).collect();
        if preset.controls.is_empty() || distinct.len() != preset.controls.len() {
            return Err(inconsistent(
                "lists no controlled settings or lists one twice".to_owned(),
            ));
        }
        if distinct.contains(preset.setting.as_str()) {
            return Err(inconsistent("controls its own setting".to_owned()));
        }
        if !distinct.is_subset(ids) {
            return Err(inconsistent(
                "controls a setting the registry does not define".to_owned(),
            ));
        }
        Ok(())
    }

    /// A release that stamps a data version writes the marker line, so its
    /// schema cannot call that setting absent.
    fn check_marker_support(&self, release: &ReleaseMapping) -> Result<(), DatasetError> {
        let marker_absent = release.data_version.is_some()
            && self
                .schemas
                .iter()
                .find(|schema| schema.id == release.schema)
                .is_some_and(|schema| {
                    schema
                        .unsupported
                        .iter()
                        .any(|setting| setting == VERSION_MARKER_SETTING_ID)
                });
        if marker_absent {
            return Err(DatasetError::Inconsistent {
                detail: format!(
                    "release `{}` has a data version but its schema lists the marker as unsupported",
                    release.minecraft_version
                ),
            });
        }
        Ok(())
    }

    fn validated_setting_ids(&self) -> Result<BTreeSet<&str>, DatasetError> {
        let ids: BTreeSet<&str> = self
            .setting_registry
            .iter()
            .map(|entry| entry.id.as_str())
            .collect();
        if ids.len() != self.setting_registry.len() {
            return Err(DatasetError::Inconsistent {
                detail: "two setting registry entries share one id".to_owned(),
            });
        }

        let current: BTreeSet<&str> = self
            .current_canonical_setting_ids
            .iter()
            .map(String::as_str)
            .collect();
        if current.len() != self.current_canonical_setting_ids.len() {
            return Err(DatasetError::Inconsistent {
                detail: "a current canonical setting is declared twice".to_owned(),
            });
        }
        if let Some(unknown) = current.iter().find(|setting| !ids.contains(**setting)) {
            return Err(DatasetError::Inconsistent {
                detail: format!(
                    "current canonical setting `{unknown}` is absent from the registry"
                ),
            });
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// A minimal but structurally complete document, so a test can break one
    /// thing at a time.
    fn document(body: &str) -> String {
        format!(
            r#"{{
              "format_version": 1,
              "revision": 3,
              "canonical_minecraft_version": "26.2",
              "setting_registry": [{{"id":"fov","key":"fov","type":"integer","category":"Video","translation_key":"options.fov","manageable":true}}],
              "current_canonical_setting_ids": ["fov"],
              "representations": [{{"key":"fov","codec":{{"kind":"decimal","min":30,"max":110}}}}],
              "schemas": [{{"id":"aaaaaaaaaaaaaaaa","supported":{{"fov":0}},"unsupported":[]}}],
              "releases": [{{"minecraft_version":"26.2","schema":"aaaaaaaaaaaaaaaa"}}]
              {body}
            }}"#
        )
    }

    /// A document whose one family applies a startup preset, with `preset` as
    /// the family's `startup_preset` value.
    fn preset_document(preset: &str) -> String {
        format!(
            r#"{{
              "format_version": 1,
              "revision": 3,
              "canonical_minecraft_version": "26.2",
              "setting_registry": [
                {{"id":"graphicsPreset","key":"graphicsPreset","type":"enum","category":"Video","translation_key":null,"manageable":true}},
                {{"id":"cloudStatus","key":"renderClouds","type":"enum","category":"Video","translation_key":null,"manageable":true}}
              ],
              "current_canonical_setting_ids": ["graphicsPreset", "cloudStatus"],
              "representations": [
                {{"key":"graphicsPreset","codec":{{"kind":"enum_token","tokens":["custom","fancy"],"quoted":true}}}},
                {{"key":"renderClouds","codec":{{"kind":"enum_token","tokens":["false","true"],"quoted":true}}}}
              ],
              "schemas": [{{"id":"aaaaaaaaaaaaaaaa","supported":{{"graphicsPreset":0,"cloudStatus":1}},"unsupported":[],"startup_preset":{preset}}}],
              "releases": [{{"minecraft_version":"26.2","schema":"aaaaaaaaaaaaaaaa"}}]
            }}"#
        )
    }

    #[test]
    fn a_startup_preset_naming_a_neutral_token_and_the_settings_it_replaces_is_read() {
        let dataset = OptionsDataset::parse(&preset_document(
            r#"{"setting":"graphicsPreset","neutral":"custom","controls":["cloudStatus"]}"#,
        ))
        .expect("a well-formed preset");

        let preset = dataset
            .schema_for("26.2")
            .and_then(|schema| schema.startup_preset.as_ref())
            .expect("the family carries its preset");
        assert_eq!(preset.setting, "graphicsPreset");
        assert_eq!(preset.neutral, "custom");
        assert_eq!(preset.controls, ["cloudStatus"]);
    }

    #[test]
    fn a_family_without_a_startup_preset_has_none() {
        let dataset = OptionsDataset::parse(&document("")).expect("valid");

        assert!(
            dataset
                .schema_for("26.2")
                .expect("mapped")
                .startup_preset
                .is_none()
        );
    }

    #[test]
    fn an_incoherent_startup_preset_refuses_the_whole_document() {
        for (why, preset) in [
            (
                "a preset held by a setting the family does not write",
                r#"{"setting":"fov","neutral":"custom","controls":["cloudStatus"]}"#,
            ),
            (
                "a neutral token its setting does not enumerate",
                r#"{"setting":"graphicsPreset","neutral":"missing","controls":["cloudStatus"]}"#,
            ),
            (
                "a preset that controls nothing",
                r#"{"setting":"graphicsPreset","neutral":"custom","controls":[]}"#,
            ),
            (
                "a controlled setting listed twice",
                r#"{"setting":"graphicsPreset","neutral":"custom","controls":["cloudStatus","cloudStatus"]}"#,
            ),
            (
                "a preset that controls its own setting",
                r#"{"setting":"graphicsPreset","neutral":"custom","controls":["graphicsPreset"]}"#,
            ),
            (
                "a controlled setting the registry does not define",
                r#"{"setting":"graphicsPreset","neutral":"custom","controls":["nothing"]}"#,
            ),
        ] {
            assert!(
                matches!(
                    OptionsDataset::parse(&preset_document(preset)),
                    Err(DatasetError::Inconsistent { .. })
                ),
                "{why} must be refused"
            );
        }
    }

    #[test]
    fn the_bundled_baseline_is_valid_and_covers_the_supported_range() {
        let bundled = OptionsDataset::bundled();
        assert_eq!(bundled.format_version, DATASET_FORMAT_VERSION);
        assert!(bundled.revision >= 1);
        assert!(
            bundled.schema_for("1.12.2").is_some(),
            "the oldest supported release must be mapped"
        );
        assert!(
            bundled
                .schema_for(&bundled.canonical_minecraft_version)
                .is_some()
        );
        assert!(
            bundled.schemas.len() < bundled.releases.len(),
            "families exist so releases with one conclusion share one entry"
        );
    }

    #[test]
    fn an_exact_lookup_never_matches_a_neighbor() {
        let bundled = OptionsDataset::bundled();
        assert!(bundled.schema_for("26.2.1").is_none());
        assert!(bundled.schema_for("99.9").is_none());
    }

    #[test]
    fn resolving_a_release_borrows_from_the_nearest_earlier_named_release() {
        let bundled = OptionsDataset::bundled();
        let named = bundled.resolve_release("26.2").expect("named");
        assert_eq!(named.borrowed_from, None);

        let between = bundled.resolve_release("26.2.1").expect("borrows");
        assert_eq!(between.borrowed_from, Some("26.2"));
        assert_eq!(between.schema, bundled.schema_for("26.2").expect("named"));

        let older = bundled.resolve_release("1.12.1");
        assert!(older.is_none(), "nothing in the dataset is earlier");
    }

    #[test]
    fn resolving_orders_releases_by_number_rather_than_by_text() {
        // As text `1.21.9` is the largest `1.21.*`; as a release `1.21.11` is.
        let bundled = OptionsDataset::bundled();
        let resolved = bundled.resolve_release("1.21.12").expect("borrows");
        assert_eq!(resolved.borrowed_from, Some("1.21.11"));
        assert!(
            bundled.resolve_release("1.9").is_none(),
            "`1.9` is older than every entry however it sorts as text"
        );
    }

    #[test]
    fn a_document_from_a_newer_format_is_refused_cleanly() {
        let error = OptionsDataset::parse(
            &document("").replace("\"format_version\": 1", "\"format_version\": 7"),
        )
        .expect_err("a future format must not be read optimistically");
        assert!(matches!(
            error,
            DatasetError::UnsupportedFormat { found: 7 }
        ));
    }

    #[test]
    fn a_document_naming_a_codec_this_build_cannot_implement_is_refused() {
        let hostile = document("").replace(
            r#"{"kind":"decimal","min":30,"max":110}"#,
            r#"{"kind":"eval","expression":"value * 2"}"#,
        );
        assert!(matches!(
            OptionsDataset::parse(&hostile).expect_err("an unknown codec must fail the document"),
            DatasetError::Malformed { .. }
        ));
    }

    #[test]
    fn an_internally_inconsistent_document_is_refused_rather_than_partly_used() {
        let cases = [
            (
                "a dangling schema reference",
                document("").replace(
                    "\"schema\":\"aaaaaaaaaaaaaaaa\"",
                    "\"schema\":\"bbbbbbbbbbbbbbbb\"",
                ),
            ),
            (
                "a representation index past the table",
                document("").replace("\"fov\":0", "\"fov\":9"),
            ),
            (
                "a setting that is both supported and unsupported",
                document("").replace("\"unsupported\":[]", "\"unsupported\":[\"fov\"]"),
            ),
            (
                "an unknown setting id",
                document("").replace("\"fov\":0", "\"guiScale\":0"),
            ),
            (
                "an unmapped canonical release",
                document("").replace(
                    "\"canonical_minecraft_version\": \"26.2\"",
                    "\"canonical_minecraft_version\": \"27.0\"",
                ),
            ),
            (
                "a codec with an unusable scale",
                document("").replace(
                    r#"{"kind":"decimal","min":30,"max":110}"#,
                    r#"{"kind":"scaled_decimal","offset":70,"scale":0,"min":null,"max":null}"#,
                ),
            ),
            (
                "an options key that would break the line format",
                document("").replace("\"key\":\"fov\"", "\"key\":\"fov:x\""),
            ),
            (
                "a managed setting stored under the data-version marker key",
                document("").replace("\"key\":\"fov\"", "\"key\":\"version\""),
            ),
        ];
        for (why, json) in cases {
            assert!(
                matches!(
                    OptionsDataset::parse(&json),
                    Err(DatasetError::Inconsistent { .. })
                ),
                "{why} must be refused"
            );
        }
    }

    #[test]
    fn only_the_marker_setting_may_use_the_data_version_key() {
        let marker = document("")
            .replace(
                r#"manageable":true}]"#,
                r#"manageable":true},{"id":"version","key":"version","type":"integer","category":null,"translation_key":null,"manageable":false}]"#,
            )
            .replace(
                r#""codec":{"kind":"decimal","min":30,"max":110}}]"#,
                r#""codec":{"kind":"decimal","min":30,"max":110}},{"key":"version","codec":{"kind":"integer","min":null,"max":null}}]"#,
            )
            .replace(r#""supported":{"fov":0}"#, r#""supported":{"fov":0,"version":1}"#);
        OptionsDataset::parse(&marker).expect("the marker setting owns its own key");

        let hijacked = marker.replace(r#""fov":0,"version":1"#, r#""fov":1,"version":1"#);
        let error = OptionsDataset::parse(&hijacked).expect_err("fov must not use the marker key");
        assert!(matches!(error, DatasetError::Inconsistent { .. }));
    }

    #[test]
    fn a_release_with_a_data_version_cannot_list_the_marker_as_unsupported() {
        let with_marker_unsupported = document("")
            .replace(
                r#"manageable":true}]"#,
                r#"manageable":true},{"id":"version","key":"version","type":"integer","category":null,"translation_key":null,"manageable":false}]"#,
            )
            .replace(r#""unsupported":[]"#, r#""unsupported":["version"]"#);
        OptionsDataset::parse(&with_marker_unsupported)
            .expect("a release that writes no marker may lack it");

        let stamped = with_marker_unsupported.replace(
            r#""schema":"aaaaaaaaaaaaaaaa"}]"#,
            r#""schema":"aaaaaaaaaaaaaaaa","data_version":3465}]"#,
        );
        let error = OptionsDataset::parse(&stamped)
            .expect_err("a stamped release writes the marker, so it cannot lack it");
        assert!(matches!(error, DatasetError::Inconsistent { .. }));
    }

    #[test]
    fn the_bundled_marker_is_supported_for_every_release_that_has_a_data_version() {
        let bundled = OptionsDataset::bundled();
        for release in &bundled.releases {
            let Some(data_version) = release.data_version else {
                continue;
            };
            let schema = bundled
                .schema_for(&release.minecraft_version)
                .expect("a mapped release has a schema");
            let representation = bundled
                .representation(schema, VERSION_MARKER_SETTING_ID)
                .unwrap_or_else(|| {
                    panic!(
                        "{} stamps data version {data_version} but does not support the marker",
                        release.minecraft_version
                    )
                });
            assert_eq!(
                representation.key, VERSION_KEY,
                "{}",
                release.minecraft_version
            );
            assert!(
                !schema
                    .unsupported
                    .iter()
                    .any(|setting| setting == VERSION_MARKER_SETTING_ID),
                "{}",
                release.minecraft_version
            );
        }
    }

    #[test]
    fn two_settings_of_one_schema_cannot_share_a_stored_key() {
        let shared = document("")
            .replace(
                r#"manageable":true}]"#,
                r#"manageable":true},{"id":"fullscreen","key":"fullscreen","type":"boolean","category":null,"translation_key":null,"manageable":true}]"#,
            )
            .replace(r#""supported":{"fov":0}"#, r#""supported":{"fov":0,"fullscreen":0}"#);
        let error = OptionsDataset::parse(&shared)
            .expect_err("one key with two writers loses a write behind a reported success");
        let DatasetError::Inconsistent { detail } = error else {
            panic!("expected an inconsistent document");
        };
        assert!(
            detail.contains("fov") && detail.contains("fullscreen"),
            "{detail}"
        );
    }

    #[test]
    fn a_valid_document_round_trips_into_the_lookups_downstream_needs() {
        let dataset = OptionsDataset::parse(&document("")).expect("valid");
        let schema = dataset.schema_for("26.2").expect("mapped");
        let representation = dataset.representation(schema, "fov").expect("supported");
        assert_eq!(representation.key, "fov");
        assert!(dataset.knows_setting("fov"));
        assert!(!dataset.knows_setting("guiScale"));
        assert!(dataset.is_current_canonical_setting("fov"));
        assert_eq!(dataset.mapped_releases().collect::<Vec<_>>(), ["26.2"]);
    }

    #[test]
    fn a_historical_registry_setting_is_not_implicitly_current() {
        let historical = document("")
            .replace(
                r#"{"id":"fov","key":"fov","type":"integer","category":"Video","translation_key":"options.fov","manageable":true}"#,
                r#"{"id":"fov","key":"fov","type":"integer","category":"Video","translation_key":"options.fov","manageable":true},{"id":"touchscreen","key":"touchscreen","type":"boolean","category":"Controls","translation_key":"options.touchscreen","manageable":true}"#,
            );
        let dataset = OptionsDataset::parse(&historical).expect("valid historical registry entry");
        assert!(dataset.knows_setting("touchscreen"));
        assert!(!dataset.is_current_canonical_setting("touchscreen"));
    }
}
