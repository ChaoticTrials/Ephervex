//! A Prism-compatible instance export through the shared archive and
//! materialization path.
//!
//! Everything here is offline: an instance export ships its mods as jars in the
//! game directory and declares no files, so no provider, key, or network is
//! involved. Archives are assembled at test time from the constants below.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write as _;
use std::path::{Path, PathBuf};

use ephervex_download::{CacheLayout, DownloadManager, DownloaderConfig, OperationReporter};
use ephervex_model::{ImportSourceKind, LoaderKind, LoaderSelection};
use ephervex_pack::{
    MaterializeRequest, OpenArtifacts, OptionalSelection, OverrideScope, PackError, PackFormat,
    PackPolicy, PackRecipe, PackSide, SideRequirement, SourceStore, analyze, materialize,
};
use tokio_util::sync::CancellationToken;

const NEOFORGE_COMPONENTS: &[u8] = br#"{
    "components": [
        {"cachedName": "Minecraft", "cachedVersion": "1.21.1", "important": true,
         "uid": "net.minecraft", "version": "1.21.1"},
        {"cachedName": "LWJGL 3", "cachedVersion": "3.3.3", "cachedVolatile": true,
         "dependencyOnly": true, "uid": "org.lwjgl3", "version": "3.3.3"},
        {"cachedName": "NeoForge", "cachedVersion": "21.1.250",
         "uid": "net.neoforged", "version": "21.1.250"}
    ],
    "formatVersion": 1
}"#;

const FABRIC_COMPONENTS: &[u8] = br#"{
    "components": [
        {"uid": "net.minecraft", "version": "1.21.1"},
        {"uid": "net.fabricmc.fabric-loader", "version": "0.16.9"}
    ],
    "formatVersion": 1
}"#;

const SETTINGS: &[u8] =
    b"InstanceType=OneSix\nJavaPath=/opt/elsewhere/bin/java\nPreLaunchCommand=touch /tmp/pwned\nname=Cavestone Repro\n";

fn zip_file(path: &Path, entries: &[(&str, &[u8])]) {
    let file = std::fs::File::create(path).expect("create archive");
    let mut writer = zip::ZipWriter::new(file);
    let options: zip::write::FileOptions<'_, '_, ()> =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, body) in entries {
        writer.start_file(*name, options).expect("start entry");
        writer.write_all(body).expect("write entry");
    }
    writer.finish().expect("finish");
}

struct Imported {
    recipe: PackRecipe,
    game: PathBuf,
    source: PathBuf,
    _workspace: tempfile::TempDir,
}

async fn import(entries: &[(&str, &[u8])]) -> Result<Imported, PackError> {
    let workspace = tempfile::tempdir().expect("temp dir");
    let archive_path = workspace.path().join("export.zip");
    zip_file(&archive_path, entries);
    let game = workspace.path().join("instance/minecraft");
    let source = workspace.path().join("instance/.launcher/source");

    let (archive, analysis) = analyze(
        &archive_path,
        &PackPolicy::for_format(PackFormat::PrismExport),
    )?;
    assert_eq!(analysis.format, PackFormat::PrismExport);
    assert!(!analysis.needs_provider_resolution());
    let manager = DownloadManager::new(DownloaderConfig::default()).expect("manager");
    let cache = CacheLayout::new(workspace.path().join("cache"));
    let materialized = materialize(MaterializeRequest {
        archive,
        analysis: &analysis,
        side: PackSide::Client,
        selection: &OptionalSelection::none(),
        game_dir: &game,
        source_dir: &source,
        manager: &manager,
        cache: &cache,
        credentials: &OpenArtifacts,
        reporter: &OperationReporter::silent("prism-import"),
        cancel: &CancellationToken::new(),
    })
    .await?;
    Ok(Imported {
        recipe: materialized.recipe,
        game,
        source,
        _workspace: workspace,
    })
}

#[tokio::test]
async fn a_wrapped_instance_export_lays_its_game_directory_down_and_keeps_its_component_list() {
    let imported = import(&[
        ("Cavestone/mmc-pack.json", NEOFORGE_COMPONENTS),
        ("Cavestone/instance.cfg", SETTINGS),
        ("Cavestone/.minecraft/mods/cavestone-1.0.jar", b"jar bytes"),
        ("Cavestone/.minecraft/config/repro.toml", b"debug = true\n"),
        ("Cavestone/.minecraft/options.txt", b"guiScale:2\n"),
    ])
    .await
    .expect("import");
    let recipe = &imported.recipe;

    assert_eq!(recipe.source_kind, ImportSourceKind::PrismExport);
    assert_eq!(recipe.original_name, "Cavestone Repro");
    assert_eq!(recipe.minecraft_version, "1.21.1");
    assert_eq!(
        recipe.loader,
        LoaderSelection::exact(LoaderKind::NeoForge, "21.1.250")
    );

    // The game directory is the instance's, without the wrapper or its name.
    assert_eq!(
        std::fs::read(imported.game.join("mods/cavestone-1.0.jar")).expect("read"),
        b"jar bytes"
    );
    assert_eq!(
        std::fs::read_to_string(imported.game.join("config/repro.toml")).expect("read"),
        "debug = true\n"
    );
    assert!(imported.game.join("options.txt").is_file());
    // The launcher's own settings are not game files.
    assert!(!imported.game.join("instance.cfg").exists());
    assert!(!imported.game.join("mmc-pack.json").exists());

    // The jar is the instance's mod, shipped rather than declared.
    let mods = recipe.recorded_mods_for(PackSide::Client);
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].file_name, "cavestone-1.0.jar");
    assert_eq!(mods[0].client, SideRequirement::Required);

    // A client export is applied in place and not duplicated into the source.
    assert_eq!(recipe.override_layers.len(), 1);
    assert_eq!(recipe.override_layers[0].scope, OverrideScope::Client);
    assert_eq!(recipe.override_layers[0].retained_at, None);
    assert!(!imported.source.join("prism/.minecraft").exists());

    assert_eq!(
        std::fs::read(imported.source.join("prism/mmc-pack.json")).expect("read"),
        NEOFORGE_COMPONENTS
    );
    assert_eq!(
        recipe.provider_metadata.manifest_file,
        Some(PathBuf::from("prism/mmc-pack.json"))
    );
    let stored = std::fs::read_to_string(imported.source.join("recipe.json")).expect("read");
    assert!(!stored.contains('\n'), "{stored}");
    assert_eq!(
        SourceStore::new(&imported.source)
            .read_recipe()
            .expect("reopen"),
        *recipe
    );
}

#[tokio::test]
async fn an_instance_settings_file_never_decides_what_runs() {
    let imported = import(&[
        ("mmc-pack.json", NEOFORGE_COMPONENTS),
        ("instance.cfg", SETTINGS),
        (".minecraft/options.txt", b"guiScale:2\n"),
    ])
    .await
    .expect("import");

    let retained = std::fs::read_dir(&imported.source)
        .expect("source dir")
        .flat_map(|entry| {
            std::fs::read_dir(entry.unwrap().path())
                .into_iter()
                .flatten()
        })
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    assert!(
        !retained.iter().any(|name| name == "instance.cfg"),
        "{retained:?}"
    );
    assert!(imported.game.join("options.txt").is_file());
}

#[tokio::test]
async fn an_export_with_the_game_directory_spelled_without_a_dot_is_read_the_same() {
    let imported = import(&[
        ("Old/mmc-pack.json", NEOFORGE_COMPONENTS),
        ("Old/minecraft/options.txt", b"guiScale:3\n"),
    ])
    .await
    .expect("import");
    assert_eq!(
        std::fs::read_to_string(imported.game.join("options.txt")).expect("read"),
        "guiScale:3\n"
    );
}

#[tokio::test]
async fn the_plain_game_directory_wins_over_the_hidden_one_as_it_does_for_the_launcher() {
    let imported = import(&[
        ("mmc-pack.json", NEOFORGE_COMPONENTS),
        ("minecraft/options.txt", b"guiScale:1\n"),
        (".minecraft/options.txt", b"guiScale:4\n"),
    ])
    .await
    .expect("import");
    assert_eq!(
        std::fs::read_to_string(imported.game.join("options.txt")).expect("read"),
        "guiScale:1\n"
    );
}

#[tokio::test]
async fn an_instance_that_never_ran_imports_with_no_game_files() {
    let imported = import(&[("mmc-pack.json", NEOFORGE_COMPONENTS)])
        .await
        .expect("import");
    assert!(imported.recipe.override_layers.is_empty());
    assert!(
        imported
            .recipe
            .recorded_mods_for(PackSide::Client)
            .is_empty()
    );
}

#[test]
fn an_instance_built_around_fabric_is_refused_at_analysis_by_name() {
    let workspace = tempfile::tempdir().expect("temp dir");
    let archive = workspace.path().join("fabric.zip");
    zip_file(
        &archive,
        &[
            ("Fabric/mmc-pack.json", FABRIC_COMPONENTS),
            ("Fabric/.minecraft/mods/a.jar", b"jar"),
        ],
    );

    let error = analyze(&archive, &PackPolicy::default())
        .map(|_| ())
        .expect_err("Fabric is not supported");
    assert!(
        matches!(&error, PackError::LoaderUnsupported { loader } if loader == "Fabric"),
        "{error:?}"
    );
}

#[tokio::test]
async fn an_instance_with_a_customized_component_is_refused_rather_than_imported_as_stock() {
    let error = import(&[
        ("Custom/mmc-pack.json", NEOFORGE_COMPONENTS),
        ("Custom/patches/net.neoforged.json", b"{}"),
        ("Custom/.minecraft/options.txt", b"guiScale:2\n"),
    ])
    .await
    .map(|_| ())
    .expect_err("a customized loader is not reproduced");
    assert!(
        matches!(&error, PackError::ComponentCustomized { component } if component == "net.neoforged"),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_game_file_aimed_at_launcher_metadata_is_refused() {
    let error = import(&[
        ("mmc-pack.json", NEOFORGE_COMPONENTS),
        (".minecraft/.launcher/instance.json", b"{}"),
    ])
    .await
    .map(|_| ())
    .expect_err("must refuse");
    assert!(
        matches!(error, PackError::EntryReserved { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_game_file_that_climbs_out_of_the_instance_is_refused() {
    let error = import(&[
        ("mmc-pack.json", NEOFORGE_COMPONENTS),
        (
            ".minecraft/../../../etc/cron.d/evil",
            b"* * * * * root sh\n",
        ),
    ])
    .await
    .map(|_| ())
    .expect_err("must refuse");
    assert!(
        matches!(error, PackError::EntryPathUnsafe { .. }),
        "{error:?}"
    );
}
