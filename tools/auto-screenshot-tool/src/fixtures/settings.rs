//! Synthetic Settings pages: General, Minecraft defaults, Java, Providers & APIs,
//! Storage, and Disk usage.

use ephervex_gui::minecraft_defaults::{CATEGORIES, WINDOW_ASPECTS, category_label};
use ephervex_gui::presentation::{cache_limit_choices, cache_limit_units};
use ephervex_gui::ui::{
    AppWindow, BuiltInPalettes, DiskUsageRow, MinecraftPreferenceRow, StorageGroupRow, ThemeSwatch,
};
use ephervex_i18n::{Arg, lookup, lookup_args};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

use super::rows;

fn strings(values: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| SharedString::from(*value))
            .collect::<Vec<_>>(),
    ))
}

/// A theme of the user's own as its card shows it: the page color and the outline.
fn custom_swatch(page: (u8, u8, u8), outline: (u8, u8, u8)) -> ThemeSwatch {
    ThemeSwatch {
        fill: Color::from_rgb_u8(page.0, page.1, page.2),
        outline: Color::from_rgb_u8(outline.0, outline.1, outline.2),
    }
}

/// The theme cards: Light and Dark, then the user's themes with their own colors.
fn set_theme_cards(ui: &AppWindow, custom: &[(&str, &str, ThemeSwatch)]) {
    let palettes = ui.global::<BuiltInPalettes>();
    let mut labels = vec![
        lookup("gui-color-scheme-light"),
        lookup("gui-color-scheme-dark"),
    ];
    let mut ids = vec!["workbench".to_owned(), "dark".to_owned()];
    let mut swatches = vec![
        ThemeSwatch {
            fill: palettes.get_workbench().background,
            outline: palettes.get_workbench().border_strong,
        },
        ThemeSwatch {
            fill: palettes.get_workbench_dark().background,
            outline: palettes.get_workbench_dark().border_strong,
        },
    ];
    for (label, id, swatch) in custom {
        labels.push((*label).to_owned());
        ids.push(format!("user:{id}"));
        swatches.push(swatch.clone());
    }
    ui.set_theme_labels(rows(labels.iter().map(SharedString::from).collect()));
    ui.set_theme_ids(rows(ids.iter().map(SharedString::from).collect()));
    ui.set_theme_swatches(rows(swatches));
}

fn open_settings(ui: &AppWindow, tab: &str) {
    ui.set_workspace_open(false);
    ui.set_settings_open(true);
    ui.set_settings_tab(tab.into());
}

pub(crate) fn general(ui: &AppWindow) {
    open_settings(ui, "General");
    ui.set_show_linked_servers(true);
    ui.set_make_default_account_operator(true);
    ui.set_operator_permission_level(4);
    ui.set_application_text_scale(100);
    ui.set_technical_text_size(12);
    set_theme_cards(
        ui,
        &[(
            "Midnight Blueprint",
            "midnight-blueprint",
            custom_swatch((11, 29, 58), (143, 184, 255)),
        )],
    );
    ui.set_themes_folder("/demo/config/ephervex/themes".into());
    ui.set_theme_problems(strings(&[]));
    ui.set_follow_mod_dependencies(true);
    ui.set_warn_on_dependency_impact(true);
    ui.set_trusted_pack_hosts(strings(&[
        "packs.example.invalid",
        "mirror.example.invalid",
    ]));
    ui.set_favorite_minecraft_versions(strings(&["1.21.1"]));
}

/// The interface theme list, with a custom theme beside the two built in.
pub(crate) fn theme_selector_open(ui: &AppWindow) {
    general(ui);
}

/// The themes folder with problems: skipped files, and themes used without
/// the branding they name.
pub(crate) fn theme_load_error(ui: &AppWindow) {
    general(ui);
    set_theme_cards(
        ui,
        &[
            (
                "Forest",
                "forest",
                custom_swatch((20, 48, 33), (160, 214, 170)),
            ),
            (
                "Midnight Blueprint",
                "midnight-blueprint",
                custom_swatch((11, 29, 58), (143, 184, 255)),
            ),
            (
                "Sunset",
                "sunset",
                custom_swatch((255, 226, 196), (122, 52, 36)),
            ),
        ],
    );
    let problem = |file: &str, reason: String| {
        SharedString::from(lookup_args(
            "gui-theme-problem",
            [("file", Arg::from(file)), ("value", Arg::from(reason))],
        ))
    };
    // In the order the themes folder is read, by file or folder name.
    let problems = vec![
        problem("Haunted Night.toml", lookup("gui-theme-problem-file-name")),
        problem(
            "forest/theme.toml",
            lookup_args(
                "gui-theme-problem-branding-outside",
                [("value", Arg::from("../shared/logo.png"))],
            ),
        ),
        problem(
            "midnight-blueprint-v2.toml",
            lookup_args(
                "gui-theme-problem-invalid-field",
                [("value", Arg::from("parent"))],
            ),
        ),
        problem(
            "midnight-blueprint.toml",
            lookup("gui-theme-problem-shadowed"),
        ),
        problem(
            "sunset.toml",
            lookup("gui-theme-problem-branding-without-folder"),
        ),
    ];
    ui.set_theme_problems(ModelRc::new(VecModel::from(problems)));
}

/// The list of theme problems, opened from the theme setting.
pub(crate) fn theme_problems(ui: &AppWindow) {
    theme_load_error(ui);
    ui.set_modal("theme-problems".into());
}

/// The About page while a theme folder replaces the logo.
pub(crate) fn theme_branding(ui: &AppWindow) {
    general(ui);
    open_settings(ui, "About & Licenses");
    ui.set_theme_logo(super::branding::theme_logo());
}

/// The `server.properties` defaults for new servers, with a few set.
pub(crate) fn settings_server_defaults(ui: &AppWindow) {
    open_settings(ui, "Server Properties");
    ui.set_server_defaults_groups(super::server_properties::default_groups(&[
        ("spawn-protection", "0"),
        ("difficulty", "normal"),
        ("allow-flight", "true"),
        ("max-players", "8"),
    ]));
    ui.set_server_defaults_edits(0);
    ui.set_server_defaults_invalid(false);
    ui.set_server_defaults_show_advanced(false);
}

const GENERAL_RELEASES: [&str; 7] = [
    "26.2", "1.21.1", "1.20.1", "1.19.4", "1.18.2", "1.16.5", "1.12.2",
];

/// The common shape of a Minecraft defaults row, before an editor fills it in.
fn preference(id: &str, label: &str, editor: &str) -> MinecraftPreferenceRow {
    MinecraftPreferenceRow {
        id: id.into(),
        label: label.into(),
        technical_id: id.into(),
        editor: editor.into(),
        overridden: true,
        can_reset: true,
        enum_index: -1,
        enum_labels: strings(&[]),
        status: lookup("gui-minecraft-compat-supported").into(),
        status_kind: "supported".into(),
        ..MinecraftPreferenceRow::default()
    }
}

fn minecraft_rows() -> Vec<MinecraftPreferenceRow> {
    let degrees = |value: &str| lookup_args("gui-minecraft-degrees", [("value", Arg::from(value))]);
    vec![
        MinecraftPreferenceRow {
            section_heading: lookup("gui-minecraft-section-general").into(),
            number_min: 30.0,
            number_max: 110.0,
            number_step: 1.0,
            number_value: 90.0,
            number_readout: degrees("90").into(),
            ..preference("fov", &lookup("gui-minecraft-preference-fov"), "slider")
        },
        MinecraftPreferenceRow {
            bool_value: true,
            dirty: true,
            ..preference("fullscreen", "Fullscreen", "toggle")
        },
        MinecraftPreferenceRow {
            enum_labels: strings(&["Fast", "Fancy", "Fabulous", "Custom"]),
            enum_index: 2,
            status: lookup("gui-minecraft-compat-unavailable").into(),
            status_kind: "unavailable".into(),
            status_detail: lookup_args(
                "gui-minecraft-compat-unavailable-detail",
                [("value", Arg::from("1.20.1"))],
            )
            .into(),
            ..preference("graphics_preset", "Graphics preset", "enum")
        },
        MinecraftPreferenceRow {
            text_value: "1600".into(),
            height_text: "900".into(),
            aspect_index: 1,
            aspect_locked: true,
            dirty: true,
            ..preference("window_size", "Window size", "window")
        },
    ]
}

pub(crate) fn minecraft_defaults(ui: &AppWindow) {
    open_settings(ui, "Minecraft");
    ui.set_minecraft_categories(rows(
        CATEGORIES
            .iter()
            .map(|category| SharedString::from(category_label(*category)))
            .collect(),
    ));
    ui.set_minecraft_aspect_labels(rows(
        WINDOW_ASPECTS
            .iter()
            .map(|aspect| SharedString::from(aspect.label()))
            .collect(),
    ));
    ui.set_minecraft_category_index(1);
    ui.set_minecraft_only_overridden(true);
    ui.set_minecraft_releases(strings(&GENERAL_RELEASES));
    ui.set_minecraft_preview_release("1.20.1".into());
    ui.set_minecraft_preference_rows(rows(minecraft_rows()));
    ui.set_minecraft_dirty(true);
    ui.set_minecraft_can_save(true);
    ui.set_minecraft_dirty_count(2);
    ui.set_minecraft_total_count(181);
}

pub(crate) fn java(ui: &AppWindow) {
    open_settings(ui, "Java");
    ui.set_java_auto_detect(true);
    ui.set_java_auto_download(true);
    ui.set_java_memory_min("1024".into());
    ui.set_java_memory_max("6144".into());
    ui.set_java_preferred_path(SharedString::default());
    ui.set_java_runtimes(rows(
        super::java::INVENTORY
            .iter()
            .map(|runtime| runtime.row())
            .collect(),
    ));
}

/// The runtime list when Java4Shell affects the runtimes: the managed one is
/// replaced before CaveStone's next launch and offers Update, the ones found on
/// the system are only reported. Java 8 is not affected.
pub(crate) fn java_advisory(ui: &AppWindow) {
    java(ui);
    let advisory = |fixed: &str, action: String| -> SharedString {
        let title = lookup_args(
            "gui-java-vulnerable-title",
            [("advisory", Arg::from("CVE-2026-114938 (Java4Shell)"))],
        );
        let fixed = lookup_args("gui-java-vulnerable-fixed", [("fixed", Arg::from(fixed))]);
        format!("{title}. {fixed} {action}").into()
    };
    let flagged = super::java::INVENTORY
        .iter()
        .map(|runtime| {
            let mut row = runtime.row();
            if std::ptr::eq(*runtime, &super::java::JAVA_17) {
                row.advisory = advisory("17.0.21.1", lookup("gui-java-vulnerable-replaced"));
                row.replaceable = true;
            } else if let Some(fixed) = [
                (&super::java::JAVA_21, "21.0.13.1"),
                (&super::java::JAVA_25, "25.0.5.1"),
            ]
            .iter()
            .find(|(affected, _)| std::ptr::eq(*runtime, *affected))
            .map(|(_, fixed)| *fixed)
            {
                row.advisory = advisory(
                    fixed,
                    lookup_args(
                        "gui-java-vulnerable-update",
                        [("mitigation", Arg::from("-XX:-UseBASE64Intrinsics"))],
                    ),
                );
            }
            row
        })
        .collect();
    ui.set_java_runtimes(rows(flagged));
}

/// Removing the managed runtime an instance still pins.
pub(crate) fn java_remove_pinned(ui: &AppWindow) {
    java(ui);
    let runtime = &super::java::JAVA_17;
    ui.set_pending_action_name(runtime.line().into());
    ui.set_pending_action_id(runtime.path.into());
    ui.set_pending_java_pinning(runtime.pinning().into());
    ui.set_pending_java_pins_known(true);
    ui.set_modal("remove-java-runtime".into());
}

pub(crate) fn providers(ui: &AppWindow) {
    open_settings(ui, "Providers & APIs");
    ui.set_default_mod_catalog("curseforge".into());
    ui.set_configured_mod_catalog("curseforge".into());
    ui.set_default_mod_catalog_is_custom(true);
    ui.set_microsoft_client_id(SharedString::default());
    ui.set_effective_microsoft_client_id("00000000-0000-4000-8000-0000000000a1".into());
    ui.set_microsoft_client_id_is_custom(false);
    ui.set_user_agent("DemoQA/1.0 (+https://example.invalid/contact)".into());
    ui.set_effective_user_agent("DemoQA/1.0 (+https://example.invalid/contact)".into());
    ui.set_user_agent_is_custom(true);
    ui.set_curseforge_key_configured(true);
    ui.set_curseforge_key_default_in_use(false);
    ui.set_curseforge_build_key_available(false);
    ui.set_curseforge_api_key(SharedString::default());
}

const CUSTOM_STORAGE_ROOT: &str = "/demo/mnt/fast-ssd/ephervex";
const DEFAULT_STORAGE_ROOT: &str = "/demo/data/ephervex";

pub(crate) fn storage(ui: &AppWindow) {
    open_settings(ui, "Storage");
    ui.set_storage_root(CUSTOM_STORAGE_ROOT.into());
    ui.set_persistent_root(CUSTOM_STORAGE_ROOT.into());
    ui.set_default_persistent_root(DEFAULT_STORAGE_ROOT.into());
    ui.set_persistent_root_is_custom(true);
    ui.set_watched_download_folders(strings(&[
        "/demo/home/Downloads",
        "/demo/home/Downloads/modpacks",
    ]));
    let choices = cache_limit_choices();
    let limit = choices
        .iter()
        .position(|choice| choice.label == "10 GiB")
        .unwrap_or_default();
    ui.set_artifact_cache_limit_labels(rows(
        choices
            .iter()
            .map(|choice| SharedString::from(choice.label.as_str()))
            .collect(),
    ));
    ui.set_artifact_cache_limit_index(i32::try_from(limit).unwrap_or_default());
    ui.set_artifact_cache_custom_index(
        i32::try_from(choices.len().saturating_sub(2)).unwrap_or(-1),
    );
    ui.set_artifact_cache_units(rows(
        cache_limit_units()
            .iter()
            .map(|unit| SharedString::from(unit.as_str()))
            .collect(),
    ));
    ui.set_artifact_cache_custom_value("10".into());
    ui.set_artifact_cache_custom_unit("GiB".into());
    ui.set_artifact_cache_used("6.3 GiB".into());
    ui.set_artifact_cache_total("10 GiB".into());
    ui.set_artifact_cache_usage_known(true);
    ui.set_artifact_cache_usage_exact(true);
    ui.set_artifact_cache_over_budget(false);
}

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// One group of the cleanup review: kind, item count, size, its largest
/// entries, and whether the review selects it.
type CleanupGroup = (&'static str, i64, u64, &'static [&'static str], bool);

const CLEANUP_GROUPS: [CleanupGroup; 4] = [
    (
        "downloaded-files",
        38,
        1_372 * MIB,
        &[
            "/demo/home/.cache/ephervex/downloads/sha1/86/86f7e437faa5a7fce15d1ddcb9eaeaea377667b8.jar",
            "/demo/home/.cache/ephervex/downloads/sha1/e9/e9d71f5ee7c92d6dc9e92ffdad17b8bd49418f98.jar",
        ],
        true,
    ),
    (
        "asset-objects",
        2_104,
        418 * MIB,
        &["/demo/home/.cache/ephervex/assets/objects/84/84a516841ba77a5b4648de2cd0dfcb30ea46dbb4"],
        true,
    ),
    (
        "unpacked-natives",
        3,
        12 * MIB,
        &["/demo/home/.cache/ephervex/natives/1.12.2"],
        true,
    ),
    (
        "hand-supplied",
        2,
        96 * MIB,
        &[
            "/demo/home/.cache/ephervex/downloads/sha1/3c/3c363836cf4e16666669a25da280a1865c2d2874.jar",
        ],
        false,
    ),
];

/// The cleanup review with the Downloaded by hand group off, as it starts.
pub(crate) fn storage_cleanup(ui: &AppWindow) {
    storage(ui);
    let groups = CLEANUP_GROUPS
        .iter()
        .map(|(kind, entries, bytes, largest, selected)| {
            let item = lookup_args(
                "gui-storage-cleanup-item",
                [
                    ("count", Arg::from(*entries)),
                    ("value", Arg::from(size(*bytes))),
                ],
            );
            StorageGroupRow {
                id: (*kind).into(),
                label: lookup(&format!("gui-storage-kind-{kind}")).into(),
                detail: lookup(&format!("gui-storage-why-{kind}")).into(),
                size: size(*bytes).into(),
                lines: rows(vec![SharedString::from(item)]),
                examples: rows(
                    largest
                        .iter()
                        .map(|path| {
                            SharedString::from(lookup_args(
                                "gui-storage-cleanup-largest",
                                [("value", Arg::from(*path))],
                            ))
                        })
                        .collect(),
                ),
                selected: *selected,
            }
        })
        .collect::<Vec<_>>();
    let (entries, bytes) = CLEANUP_GROUPS
        .iter()
        .filter(|group| group.4)
        .fold((0, 0), |(entries, bytes), group| {
            (entries + group.1, bytes + group.2)
        });
    ui.set_storage_plan_id(1);
    ui.set_storage_plan_empty(false);
    ui.set_storage_plan_items(rows(groups));
    ui.set_storage_plan_kept(rows(vec![SharedString::from(lookup_args(
        "gui-storage-kept-required",
        [
            ("kind", Arg::from(lookup("gui-storage-kind-libraries"))),
            ("value", Arg::from(size(824 * MIB))),
        ],
    ))]));
    ui.set_storage_plan_incomplete(false);
    ui.set_storage_plan_summary(
        lookup_args(
            "gui-storage-cleanup-summary",
            [
                ("count", Arg::from(entries)),
                ("value", Arg::from(size(bytes))),
            ],
        )
        .into(),
    );
    ui.set_storage_plan_nothing_selected(false);
    ui.set_storage_plan_confirm(
        lookup_args(
            "gui-storage-cleanup-confirm",
            [("value", Arg::from(size(bytes)))],
        )
        .into(),
    );
    ui.set_modal("storage-cleanup".into());
}

/// Mirrors the launcher's binary size reading: whole units bare, others to one decimal.
fn size(bytes: u64) -> String {
    for (scale, label) in [(GIB, "GiB"), (MIB, "MiB")] {
        if bytes >= scale {
            if bytes.is_multiple_of(scale) {
                return format!("{} {label}", bytes / scale);
            }
            #[allow(clippy::cast_precision_loss)]
            let value = bytes as f64 / scale as f64;
            return format!("{value:.1} {label}");
        }
    }
    format!("{bytes} B")
}

/// One category: id, name key, detail key, size in MiB, and its folders.
type Category = (
    &'static str,
    &'static str,
    &'static str,
    u64,
    &'static [&'static str],
);

const CATEGORIES_MEASURED: [Category; 10] = [
    (
        "shared_game_files",
        "gui-disk-usage-shared-game-files",
        "gui-disk-usage-shared-game-files-detail",
        6246,
        &["/demo/ephervex/shared"],
    ),
    (
        "client_instances",
        "gui-disk-usage-client-instances",
        "gui-disk-usage-client-instances-detail",
        4710,
        &["/demo/ephervex/instances"],
    ),
    (
        "download_cache",
        "gui-disk-usage-download-cache",
        "gui-disk-usage-download-cache-detail",
        2970,
        &[
            "/demo/cache/ephervex/downloads",
            "/demo/cache/ephervex/metadata",
        ],
    ),
    (
        "java_runtimes",
        "gui-disk-usage-java-runtimes",
        "gui-disk-usage-java-runtimes-detail",
        1830,
        &["/demo/ephervex/runtimes"],
    ),
    (
        "mods",
        "gui-disk-usage-mods",
        "gui-disk-usage-mods-detail",
        1320,
        &[],
    ),
    (
        "local_servers",
        "gui-disk-usage-local-servers",
        "gui-disk-usage-local-servers-detail",
        870,
        &["/demo/ephervex/servers"],
    ),
    (
        "snapshots",
        "gui-disk-usage-snapshots",
        "gui-disk-usage-snapshots-detail",
        410,
        &[],
    ),
    (
        "logs",
        "gui-disk-usage-logs",
        "gui-disk-usage-logs-detail",
        138,
        &["/demo/ephervex/logs"],
    ),
    (
        "recovery",
        "gui-disk-usage-recovery",
        "gui-disk-usage-recovery-detail",
        64,
        &[],
    ),
    (
        "launcher_state",
        "gui-disk-usage-launcher-state",
        "gui-disk-usage-launcher-state-detail",
        12,
        &["/demo/config/ephervex"],
    ),
];

/// The retention split of the measurement above: id, name key, detail key, MiB.
/// Persistent takes whatever the other three leave.
fn retention_parts(total: u64) -> [(&'static str, &'static str, &'static str, u64); 4] {
    let regenerable = (6246 + 2970 + 1830) * MIB;
    let temporary = 1900 * MIB;
    let recovery = 64 * MIB;
    let persistent = total - regenerable - temporary - recovery;
    [
        (
            "persistent",
            "gui-disk-usage-retention-persistent",
            "gui-disk-usage-retention-persistent-detail",
            persistent,
        ),
        (
            "temporary",
            "gui-disk-usage-retention-temporary",
            "gui-disk-usage-retention-temporary-detail",
            temporary,
        ),
        (
            "regenerable",
            "gui-disk-usage-retention-regenerable",
            "gui-disk-usage-retention-regenerable-detail",
            regenerable,
        ),
        (
            "recovery",
            "gui-disk-usage-retention-recovery",
            "gui-disk-usage-retention-recovery-detail",
            recovery,
        ),
    ]
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn share(bytes: u64, total: u64) -> f32 {
    (bytes as f64 / total as f64) as f32
}

fn usage_total() -> u64 {
    CATEGORIES_MEASURED
        .iter()
        .map(|category| category.3 * MIB)
        .sum()
}

pub(crate) fn disk_usage(ui: &AppWindow) {
    open_settings(ui, "Storage");
    let total = usage_total();
    ui.set_disk_usage_state("measured".into());
    ui.set_disk_usage_total(size(total).into());
    ui.set_disk_usage_measured_at(
        lookup_args(
            "gui-disk-usage-measured-at",
            [("value", Arg::from("2026-10-08 14:32"))],
        )
        .into(),
    );
    ui.set_disk_usage_retention(rows(
        retention_parts(total)
            .into_iter()
            .map(|(id, label, detail, bytes)| DiskUsageRow {
                id: id.into(),
                label: lookup(label).into(),
                detail: lookup(detail).into(),
                size: size(bytes).into(),
                fraction: share(bytes, total),
                locations: strings(&[]),
            })
            .collect(),
    ));
    ui.set_disk_usage_categories(rows(
        CATEGORIES_MEASURED
            .iter()
            .map(|(id, label, detail, mib, locations)| DiskUsageRow {
                id: (*id).into(),
                label: lookup(label).into(),
                detail: lookup(detail).into(),
                size: size(mib * MIB).into(),
                fraction: share(mib * MIB, total),
                locations: strings(locations),
            })
            .collect(),
    ));
    ui.set_disk_usage_incomplete(true);
    ui.set_disk_usage_incomplete_text(
        lookup_args("gui-disk-usage-incomplete", [("count", Arg::from(1_i64))]).into(),
    );
    ui.set_disk_usage_unreadable(strings(&[
        "/demo/ephervex/instances/cavestone/minecraft/saves/backup-2",
    ]));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::capture::{CaptureOptions, Dimensions, ThemeName, generate};
    use crate::catalog::STATES;

    #[test]
    fn measured_usage_adds_up_and_every_text_resolves() {
        let _session = crate::capture::render_session();
        let total = usage_total();
        let retention: u64 = retention_parts(total).iter().map(|part| part.3).sum();
        assert_eq!(retention, total);
        for (_, label, detail, _, _) in CATEGORIES_MEASURED {
            assert!(ephervex_i18n::has(label) && ephervex_i18n::has(detail));
        }
        assert!(
            cache_limit_choices()
                .iter()
                .any(|choice| choice.label == "10 GiB")
        );
    }

    #[test]
    fn every_settings_state_renders_at_full_hd() {
        let _session = crate::capture::render_session();
        let wanted = [
            "settings-general",
            "settings-minecraft-defaults",
            "settings-java",
            "settings-providers",
            "settings-storage",
            "settings-disk-usage",
        ];
        let states: Vec<_> = STATES
            .iter()
            .filter(|state| wanted.contains(&state.name))
            .copied()
            .collect();
        assert_eq!(states.len(), wanted.len());
        let output = tempfile::tempdir().expect("temporary output");
        let files = generate(&CaptureOptions {
            states: &states,
            themes: &[ThemeName::Light],
            sizes: &[Dimensions::HD],
            output: output.path(),
            derive_1080: false,
        })
        .expect("capture the settings states");
        assert_eq!(files.len(), wanted.len());
        assert!(files.iter().all(|file| file.is_file()));
    }
}
