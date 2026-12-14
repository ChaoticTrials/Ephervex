//! Normalized global Minecraft preferences and generated `options.txt`
//! compatibility.
//!
//! # The feature in one sentence
//!
//! Configure Minecraft settings once, and have every *newly created or
//! imported* client instance come up with them applied, without ever copying
//! one release's `options.txt` into another release's instance.
//!
//! # Two generated documents, two different questions
//!
//! * [`MinecraftPreferenceCatalog`] answers "which settings does this Ephervex
//!   build expose, and what product shape does each have". It is bundled,
//!   application-owned, and has no remote form at all.
//! * [`OptionsDataset`] answers "how does this exact Minecraft release persist
//!   this canonical setting". It ships bundled and may also arrive from a
//!   remote feed.
//!
//! [`ConfiguredPreferences`] is where the two meet: a sparse, typed set of
//! values keyed by [`PreferenceId`], resolved against one exact release by
//! [`plan_managed_preferences`] and written by [`apply_managed_preferences`].
//! A compatibility update can extend a shipped preference to a new Minecraft
//! release; it can never make a new preference exist.
//!
//! # Four rules, and where each is enforced
//!
//! * **Never copy a foreign options file**. Preferences are held as typed,
//!   normalized values in [`GlobalMinecraftPreferences`]; nothing in this crate
//!   can express "the file from my other instance".
//! * **Never rewrite what you were not asked to**. [`ParsedOptions`] is
//!   line-preserving, so unknown keys, mod settings, comments, and the version
//!   marker survive an edit byte for byte, and only *managed* preferences
//!   override what an imported pack shipped.
//! * **Never assume a key means the same thing in every release**. What each
//!   release stores comes from a generated compatibility dataset built by
//!   static analysis of official client JARs
//!   (`tools/minecraft-options/update.py`). What the data does not establish
//!   is *unknown*, and unknown is never written; a release newer than the data
//!   uses the nearest earlier release's, and says so.
//! * **Never let remote data compute anything**. The dataset can travel over
//!   the network so a new Minecraft release does not need a new Ephervex
//!   release, so its codecs are a closed set of typed variants
//!   ([`OptionCodec`]) rather than expressions. A variant this build does not
//!   implement fails the whole document.
//!
//! # Where the knowledge comes from at run time
//!
//! ```text
//! valid cached remote feed, newer than the bundled baseline
//!     -> bundled baseline compiled into this build
//! ```
//!
//! A fresh offline installation uses the baseline, which covers every release
//! verified when the build shipped. [`OptionsFeed`] refreshes the remote copy
//! in the background and only replaces the cache with a document that fully
//! validated, so a bad publish cannot brick preference application.
//!
//! # What this crate deliberately does not do
//!
//! It does not know where instances live, what a `ClientRecord` is, or when
//! creation happens - [`apply_to_game_directory`] takes a directory and a
//! version string. Sequencing it into instance creation is `ephervex-core`'s
//! job, reading the settings out of `config.toml` is `ephervex-storage`'s shape
//! to describe, and resolving a release's language catalog belongs to
//! `ephervex-minecraft`, which owns Mojang metadata; this crate takes the
//! verdict as [`LanguageAvailability`].

pub mod apply;
pub mod catalog;
pub mod codec;
pub mod compatibility;
pub mod dataset;
pub mod early_window;
pub mod error;
pub mod feed;
pub mod file;
pub mod input;
pub mod preference;
pub mod preferences;
pub mod raw_lines;

pub use apply::{
    LanguageAvailability, OPTIONS_FILE_NAME, PlannedPreference, PreferenceApplication,
    PreferenceDisposition, PreferencePlan, SkipReason, SkippedPreference,
    apply_managed_preferences, apply_plan, apply_to_game_directory, plan_managed_preferences,
};
pub use catalog::{
    CatalogError, EnumValuePresentation, FieldRole, KeyBindingDefaultPresentation,
    MinecraftPreferenceCatalog, MinecraftPreferenceDescriptor, PREFERENCE_CATALOG_FORMAT_VERSION,
    PreferenceCategory, PreferenceExclusion, PreferenceField, PreferencePresentation,
    PresentationTier,
};
pub use codec::{OptionCodec, SettingValue, Unrepresentable};
pub use compatibility::{
    CompatibilitySource, OptionsCompatibility, PreferenceComponent, PreferenceSupport, PresetGuard,
    ReleaseSupport, ResolvedField,
};
pub use dataset::{
    DATASET_FORMAT_VERSION, DatasetError, OptionsDataset, RegistrySetting, ReleaseMapping,
    Representation, ResolvedRelease, SchemaFamily, StartupPreset,
};
pub use early_window::{
    EARLY_WINDOW_CONFIG_FILE, EarlyWindowOutcome, EarlyWindowRefusal, apply_early_window_size,
};
pub use error::OptionsError;
pub use feed::{DEFAULT_FEED_URL, FeedError, FeedSource, OPTIONS_FEED_CACHE_KEY, OptionsFeed};
pub use file::{ParsedOptions, VERSION_KEY};
pub use input::{InputBinding, MouseButton, PhysicalKey};
pub use preference::{
    ConfiguredPreference, ConfiguredPreferences, FiniteDecimal, InvalidPreferenceId,
    LoadedConfiguredPreferences, MinecraftPreferenceValue, PreferenceId, PreferenceValueError,
    PreferenceValueProblem, PreferenceValueShape,
};
pub use preferences::{
    GlobalMinecraftPreferences, GuiScalePreference, InvalidPreferenceValue, LoadedPreferences,
    MAXIMUM_FOV_DEGREES, MINIMUM_FOV_DEGREES, Managed, PreferenceKey, PreferenceValue, WindowSize,
};
pub use raw_lines::{RawLineProblem, RawOptionLines, RejectedRawLine};
