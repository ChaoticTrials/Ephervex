//! Mod isolation keeps every round loadable from what the jars themselves
//! declare, for a host whose mods no catalog describes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use ephervex_core::{
    App, CoreError, InstalledHost, IsolationConfidence, IsolationError, IsolationRequest,
    IsolationRound, IsolationStep, Paths, RoundAnswer,
};
use ephervex_model::{LoaderKind, LoaderSelection};
use ephervex_storage::{NewClient, Registry};
use tokio_util::sync::CancellationToken;

/// A NeoForge client whose jars were copied in by hand, as an imported Prism
/// export leaves them: no recipe, so nothing records what any jar requires.
struct Imported {
    _directory: tempfile::TempDir,
    paths: Paths,
    root: PathBuf,
    host: InstalledHost,
    /// Each jar's file name and the mod ids it requires, as written.
    requires: BTreeMap<String, Vec<String>>,
    /// Which jar provides each mod id, as written.
    provided_by: BTreeMap<String, String>,
}

impl Imported {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::rooted_at(directory.path());
        let registry = Registry::open(paths.clone()).unwrap();
        let client = registry
            .create_client(NewClient::new(
                "Imported",
                "1.21.1",
                LoaderSelection::exact(LoaderKind::NeoForge, "21.1.250"),
            ))
            .unwrap();
        registry.publish_client(&client).unwrap();
        std::fs::create_dir_all(client.root.join("minecraft/mods")).unwrap();
        Self {
            _directory: directory,
            paths,
            root: client.root,
            host: InstalledHost::Instance(client.id),
            requires: BTreeMap::new(),
            provided_by: BTreeMap::new(),
        }
    }

    fn app(&self) -> App {
        App::open_at(self.paths.clone()).unwrap()
    }

    /// Writes `<id>.jar`, declaring mod `id` and requiring `requires`.
    fn jar(&mut self, id: &str, requires: &[&str]) {
        self.jar_packing(id, requires, &[]);
    }

    /// Writes `<id>.jar`, which also packs one jar per id in `packs`.
    fn jar_packing(&mut self, id: &str, requires: &[&str], packs: &[&str]) {
        let mut entries = vec![(
            "META-INF/neoforge.mods.toml".to_owned(),
            metadata(id, requires).into_bytes(),
        )];
        if !packs.is_empty() {
            let listing: Vec<String> = packs
                .iter()
                .map(|packed| format!(r#"{{"path":"META-INF/jarjar/{packed}.jar"}}"#))
                .collect();
            entries.push((
                "META-INF/jarjar/metadata.json".to_owned(),
                format!(r#"{{"jars":[{}]}}"#, listing.join(",")).into_bytes(),
            ));
            for packed in packs {
                entries.push((
                    format!("META-INF/jarjar/{packed}.jar"),
                    zip(&[(
                        "META-INF/neoforge.mods.toml".to_owned(),
                        metadata(packed, &[]).into_bytes(),
                    )]),
                ));
                self.provided_by
                    .entry((*packed).to_owned())
                    .or_insert_with(|| format!("{id}.jar"));
            }
        }
        std::fs::write(self.mods_dir().join(format!("{id}.jar")), zip(&entries)).unwrap();
        self.requires.insert(
            format!("{id}.jar"),
            requires
                .iter()
                .map(|&required| required.to_owned())
                .collect(),
        );
        self.provided_by.insert(id.to_owned(), format!("{id}.jar"));
    }

    /// Writes a jar that carries only Fabric metadata, which NeoForge does not read.
    fn fabric_jar(&self, id: &str) {
        let body = format!(r#"{{"schemaVersion":1,"id":"{id}","depends":{{"fabric-api":"*"}}}}"#);
        std::fs::write(
            self.mods_dir().join(format!("{id}.jar")),
            zip(&[("fabric.mod.json".to_owned(), body.into_bytes())]),
        )
        .unwrap();
    }

    fn mods_dir(&self) -> PathBuf {
        self.root.join("minecraft/mods")
    }

    /// The jars the loader reads now.
    fn enabled_on_disk(&self) -> BTreeSet<String> {
        std::fs::read_dir(self.mods_dir())
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| {
                Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("jar"))
            })
            .collect()
    }

    /// Fails when an enabled jar requires a mod id whose jar is not enabled.
    fn assert_loadable(&self, enabled: &BTreeSet<String>, context: &str) {
        for jar in enabled {
            for required in &self.requires[jar] {
                let provider = &self.provided_by[required];
                assert!(
                    enabled.contains(provider),
                    "{context}: {jar} requires {required}, but {provider} is disabled"
                );
            }
        }
    }
}

fn metadata(id: &str, requires: &[&str]) -> String {
    let mut toml = format!(
        "modLoader=\"javafml\"\nloaderVersion=\"[1,)\"\n[[mods]]\nmodId=\"{id}\"\n\
         [[dependencies.{id}]]\nmodId=\"neoforge\"\ntype=\"required\"\n\
         [[dependencies.{id}]]\nmodId=\"minecraft\"\ntype=\"required\"\n"
    );
    for required in requires {
        write!(
            toml,
            "[[dependencies.{id}]]\nmodId=\"{required}\"\ntype=\"required\"\nside=\"BOTH\"\n"
        )
        .unwrap();
    }
    toml
}

fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in entries {
        zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn jar(id: &str) -> PathBuf {
    Path::new("mods").join(format!("{id}.jar"))
}

fn names(paths: &[PathBuf]) -> BTreeSet<String> {
    paths
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn request() -> IsolationRequest {
    IsolationRequest {
        pinned: Vec::new(),
        accept_unrecorded: false,
        accept_missing: false,
        accept_unknown: false,
        linked_servers: Vec::new(),
    }
}

/// A modpack's shape in small: libraries several mods share, a chain of
/// requirements, a library packed inside another mod, and mods that need
/// nothing.
fn modpack() -> Imported {
    let mut host = Imported::new();
    host.jar("geckolib", &[]);
    host.jar("fzzy_config", &[]);
    host.jar("voltaic", &[]);
    host.jar("electrodynamics", &["voltaic"]);
    host.jar("ribbits", &["geckolib"]);
    host.jar("cnb", &["geckolib"]);
    host.jar("emi_loot", &["fzzy_config"]);
    host.jar("modonomicon", &["geckolib"]);
    host.jar("pastel", &["modonomicon"]);
    host.jar_packing("lithostitched", &[], &["apollib"]);
    host.jar("structures", &["apollib"]);
    for independent in ["alpha", "bravo", "charlie", "delta", "echo"] {
        host.jar(independent, &[]);
    }
    host
}

#[test]
fn a_library_required_by_jar_metadata_stays_beside_the_mod_that_requires_it() {
    let mut host = Imported::new();
    host.jar("geckolib", &[]);
    host.jar("ribbits", &["geckolib"]);
    host.jar("alpha", &[]);
    host.jar("bravo", &[]);
    let app = host.app();

    let plan = app.plan_isolation(host.host, &[]).unwrap();
    assert!(plan.unknown.is_empty(), "{:?}", plan.unknown);
    assert!(plan.unrecorded.is_empty());
    let ribbits = plan
        .candidates
        .iter()
        .find(|candidate| candidate.root == jar("ribbits"))
        .unwrap();
    assert_eq!(
        names(&ribbits.closure),
        names(&[jar("geckolib"), jar("ribbits")])
    );

    let round = app
        .begin_isolation(host.host, request(), &CancellationToken::new())
        .unwrap();
    let state = app.isolation_state(host.host).unwrap().unwrap();
    assert!(!state.reduced_confidence);
    host.assert_loadable(&names(&round.enabled), "first round");
    host.assert_loadable(&host.enabled_on_disk(), "first round on disk");
}

#[test]
fn a_round_never_enables_a_mod_whose_required_jar_is_disabled() {
    let host = modpack();
    let app = host.app();
    // Every answer sequence over a few dozen deterministic patterns, so the
    // search visits subsets, complements, and finer granularities.
    for pattern in 0_u32..24 {
        let mut step = IsolationStep::AwaitingAnswer(
            app.begin_isolation(host.host, request(), &CancellationToken::new())
                .unwrap(),
        );
        let mut answered = 0_u32;
        while let IsolationStep::AwaitingAnswer(round) = step {
            let context = format!("pattern {pattern}, round {}", round.index);
            host.assert_loadable(&names(&round.enabled), &context);
            host.assert_loadable(&host.enabled_on_disk(), &context);
            let answer = if (pattern >> (answered % 5)) & 1 == 1 {
                RoundAnswer::Reproduced
            } else {
                RoundAnswer::DidNotReproduce
            };
            answered += 1;
            step = app.answer_isolation_round(host.host, answer).unwrap();
        }
        if let IsolationStep::Complete(outcome) = &step {
            host.assert_loadable(
                &names(&outcome.enabled),
                &format!("pattern {pattern} result"),
            );
        }
        app.cancel_isolation(host.host, &CancellationToken::new())
            .unwrap();
    }
}

#[test]
fn a_requirement_no_jar_provides_is_named_and_needs_the_opt_in() {
    let mut host = Imported::new();
    host.jar("electrodynamics", &["voltaic"]);
    host.jar("alpha", &[]);
    host.fabric_jar("croptopia");
    let app = host.app();

    let plan = app.plan_isolation(host.host, &[]).unwrap();
    let unknown: Vec<(String, Vec<String>)> = plan
        .unknown
        .iter()
        .map(|unknown| (unknown.name.clone(), unknown.unprovided.clone()))
        .collect();
    assert_eq!(
        unknown,
        [
            ("croptopia.jar".to_owned(), Vec::new()),
            ("electrodynamics.jar".to_owned(), vec!["voltaic".to_owned()]),
        ]
    );

    let refused = app
        .begin_isolation(host.host, request(), &CancellationToken::new())
        .unwrap_err();
    assert!(
        matches!(
            refused,
            CoreError::Isolation(IsolationError::UnknownRequirements { .. })
        ),
        "{refused:?}"
    );
    assert!(app.snapshots(host.host).unwrap().is_empty());

    app.begin_isolation(
        host.host,
        IsolationRequest {
            accept_unknown: true,
            ..request()
        },
        &CancellationToken::new(),
    )
    .unwrap();
    let state = app.isolation_state(host.host).unwrap().unwrap();
    assert!(state.accepted_unknown);
    assert!(state.confidence_is_reduced());
}

#[test]
fn a_library_packed_inside_another_jar_ties_its_dependents_to_that_jar() {
    let mut host = Imported::new();
    host.jar_packing("lithostitched", &[], &["apollib"]);
    host.jar("structures", &["apollib"]);
    host.jar("alpha", &[]);
    let app = host.app();

    let plan = app.plan_isolation(host.host, &[]).unwrap();
    assert!(plan.unknown.is_empty(), "{:?}", plan.unknown);
    let structures = plan
        .candidates
        .iter()
        .find(|candidate| candidate.root == jar("structures"))
        .unwrap();
    assert!(structures.closure.contains(&jar("lithostitched")));
}

#[test]
fn a_library_several_jars_pack_ties_every_requirer_to_the_library_itself() {
    let mut host = Imported::new();
    // Two mods pack a copy of one module; the library packs every module.
    host.jar_packing("artifacts", &[], &["cca_base"]);
    host.jar_packing("comforts", &[], &["cca_base"]);
    host.jar_packing("cardinal", &[], &["cca_base", "cca_entity", "cca_world"]);
    host.jar("bomd", &["cca_base"]);
    host.jar("trinkets", &["cca_base"]);
    let app = host.app();

    let plan = app.plan_isolation(host.host, &[]).unwrap();
    assert!(plan.unknown.is_empty(), "{:?}", plan.unknown);
    for requirer in ["bomd", "trinkets"] {
        let closure = &plan
            .candidates
            .iter()
            .find(|candidate| candidate.root == jar(requirer))
            .unwrap()
            .closure;
        assert_eq!(
            names(closure),
            names(&[jar(requirer), jar("cardinal")]),
            "{requirer}"
        );
    }
}

/// Answers until a round leaves `wanted` disabled, and returns that round.
fn round_disabling(app: &App, host: &Imported, wanted: &Path) -> IsolationRound {
    let mut step = IsolationStep::AwaitingAnswer(
        app.begin_isolation(host.host, request(), &CancellationToken::new())
            .unwrap(),
    );
    loop {
        let IsolationStep::AwaitingAnswer(round) = step else {
            panic!(
                "the search ended before a round disabled {}",
                wanted.display()
            );
        };
        if round.disabled.iter().any(|path| path == wanted) {
            return round;
        }
        step = app
            .answer_isolation_round(host.host, RoundAnswer::DidNotReproduce)
            .unwrap();
    }
}

#[test]
fn a_mod_kept_for_one_round_loads_with_its_requirements_in_that_round_only() {
    let host = modpack();
    let app = host.app();
    let round = round_disabling(&app, &host, &jar("ribbits"));

    let kept = app
        .keep_isolation_mods_this_round(host.host, &[jar("ribbits")])
        .unwrap();
    assert_eq!(kept.index, round.index);
    assert_eq!(kept.kept, [jar("ribbits")]);
    assert!(kept.enabled.contains(&jar("ribbits")));
    assert!(kept.enabled.contains(&jar("geckolib")));
    assert_eq!(names(&kept.enabled), host.enabled_on_disk());
    host.assert_loadable(&host.enabled_on_disk(), "kept round");
    let state = app.isolation_state(host.host).unwrap().unwrap();
    assert_eq!(state.current_round.as_ref(), Some(&kept));

    let IsolationStep::AwaitingAnswer(next) = app
        .answer_isolation_round(host.host, RoundAnswer::DidNotReproduce)
        .unwrap()
    else {
        panic!("expected another round");
    };
    assert!(next.kept.is_empty());
    let state = app.isolation_state(host.host).unwrap().unwrap();
    assert_eq!(state.history.last().unwrap().round, kept);
}

#[test]
fn only_a_tested_candidate_can_be_kept_or_pinned() {
    let host = modpack();
    let app = host.app();
    app.begin_isolation(host.host, request(), &CancellationToken::new())
        .unwrap();
    for refused in [
        app.keep_isolation_mods_this_round(host.host, &[jar("nonexistent")])
            .map(|_| ()),
        app.pin_isolation_mods(host.host, &[jar("nonexistent")])
            .map(|_| ()),
    ] {
        assert!(matches!(
            refused,
            Err(CoreError::Isolation(IsolationError::NotACandidate { .. }))
        ));
    }
}

#[test]
fn a_mod_pinned_during_a_round_stays_enabled_for_the_rest_of_the_session() {
    let host = modpack();
    let app = host.app();
    round_disabling(&app, &host, &jar("geckolib"));
    let answered_before_pin = app
        .isolation_state(host.host)
        .unwrap()
        .unwrap()
        .history
        .len();

    let IsolationStep::AwaitingAnswer(mut round) = app
        .pin_isolation_mods(host.host, &[jar("geckolib")])
        .unwrap()
    else {
        panic!("expected a round after pinning");
    };
    let state = app.isolation_state(host.host).unwrap().unwrap();
    assert!(state.plan.pinned.contains(&jar("geckolib")));
    assert!(!state.suspects.contains(&jar("geckolib")));
    assert_eq!(state.history.len(), answered_before_pin);

    loop {
        assert!(
            round.enabled.contains(&jar("geckolib")),
            "round {}",
            round.index
        );
        assert!(host.enabled_on_disk().contains("geckolib.jar"));
        host.assert_loadable(&host.enabled_on_disk(), "pinned round");
        match app
            .answer_isolation_round(host.host, RoundAnswer::Reproduced)
            .unwrap()
        {
            IsolationStep::AwaitingAnswer(next) => round = next,
            IsolationStep::Complete(_) => break,
            IsolationStep::Contradiction(contradiction) => panic!("{contradiction:?}"),
        }
    }
    let report = app.finish_isolation(host.host).unwrap();
    assert!(report.pinned.contains(&jar("geckolib")));
    assert!(!report.excluded_roots.contains(&jar("geckolib")));
}

#[test]
fn undoing_an_answer_from_before_a_pin_keeps_the_pinned_mod_enabled() {
    let host = modpack();
    let app = host.app();
    let first = app
        .begin_isolation(host.host, request(), &CancellationToken::new())
        .unwrap();
    let pinned = first
        .disabled
        .iter()
        .find(|path| {
            app.isolation_state(host.host)
                .unwrap()
                .unwrap()
                .plan
                .candidates
                .iter()
                .any(|candidate| &candidate.root == *path)
        })
        .cloned()
        .expect("the first round disables a candidate");
    app.answer_isolation_round(host.host, RoundAnswer::DidNotReproduce)
        .unwrap();
    app.pin_isolation_mods(host.host, std::slice::from_ref(&pinned))
        .unwrap();

    let undone = app.undo_isolation_round(host.host).unwrap();
    assert!(undone.enabled.contains(&pinned));
    assert!(!undone.enabled_roots.contains(&pinned));
    assert_eq!(names(&undone.enabled), host.enabled_on_disk());
    let state = app.isolation_state(host.host).unwrap().unwrap();
    assert!(!state.suspects.contains(&pinned));
    assert!(state.history.is_empty());
}

#[test]
fn a_round_that_could_not_be_tested_narrows_nothing_and_reduces_confidence() {
    let host = modpack();
    let app = host.app();
    let first = app
        .begin_isolation(host.host, request(), &CancellationToken::new())
        .unwrap();
    let suspects = app.isolation_state(host.host).unwrap().unwrap().suspects;

    let IsolationStep::AwaitingAnswer(next) = app
        .answer_isolation_round(host.host, RoundAnswer::CouldNotTest)
        .unwrap()
    else {
        panic!("expected another round");
    };
    assert_eq!(next.index, first.index + 1);
    assert_ne!(next.enabled, first.enabled);
    let state = app.isolation_state(host.host).unwrap().unwrap();
    assert_eq!(state.suspects, suspects);
    assert!(state.contradiction.is_none());
    assert!(state.confidence_is_reduced());

    let mut step = IsolationStep::AwaitingAnswer(next);
    while let IsolationStep::AwaitingAnswer(_) = step {
        step = app
            .answer_isolation_round(host.host, RoundAnswer::Reproduced)
            .unwrap();
    }
    let report = app.finish_isolation(host.host).unwrap();
    assert!(report.reduced_confidence);
    assert_eq!(report.rounds_not_tested, 1);
    assert_eq!(report.confidence, IsolationConfidence::SmallestReached);
}

#[test]
fn a_confirmation_that_could_not_be_tested_is_asked_again() {
    let mut host = Imported::new();
    host.jar("alpha", &[]);
    let app = host.app();
    let first = app
        .begin_isolation(host.host, request(), &CancellationToken::new())
        .unwrap();

    let IsolationStep::AwaitingAnswer(again) = app
        .answer_isolation_round(host.host, RoundAnswer::CouldNotTest)
        .unwrap()
    else {
        panic!("expected the same configuration again");
    };
    assert_eq!(again.index, first.index + 1);
    assert_eq!(again.enabled, first.enabled);
    assert!(matches!(
        app.answer_isolation_round(host.host, RoundAnswer::Reproduced)
            .unwrap(),
        IsolationStep::Complete(_)
    ));
}

/// A host of mods that require nothing, so the search alone decides each round.
fn independent(ids: &[&str]) -> Imported {
    let mut host = Imported::new();
    for id in ids {
        host.jar(id, &[]);
    }
    host
}

fn jars(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|id| format!("{id}.jar")).collect()
}

#[test]
fn pinning_during_a_complement_still_asks_every_complement_history_does_not_answer() {
    let host = independent(&["a", "b", "c", "d"]);
    let app = host.app();
    let mut step = IsolationStep::AwaitingAnswer(
        app.begin_isolation(host.host, request(), &CancellationToken::new())
            .unwrap(),
    );
    // Issue gone every time, up to and including the round without `b`.
    loop {
        let IsolationStep::AwaitingAnswer(round) = step else {
            panic!("the search ended before the round without b");
        };
        let without_b = names(&round.enabled) == jars(&["a", "c", "d"]);
        step = app
            .answer_isolation_round(host.host, RoundAnswer::DidNotReproduce)
            .unwrap();
        if without_b {
            break;
        }
    }

    let mut step = app.pin_isolation_mods(host.host, &[jar("a")]).unwrap();
    let mut asked = Vec::new();
    while let IsolationStep::AwaitingAnswer(round) = step {
        asked.push(names(&round.enabled));
        step = app
            .answer_isolation_round(host.host, RoundAnswer::DidNotReproduce)
            .unwrap();
    }
    assert!(asked.contains(&jars(&["a", "b", "d"])), "{asked:?}");
    assert!(asked.contains(&jars(&["a", "b", "c"])), "{asked:?}");
}

#[test]
fn a_round_kept_up_to_every_suspect_cannot_be_answered_issue_gone() {
    let host = independent(&["a", "b"]);
    let app = host.app();
    let first = app
        .begin_isolation(host.host, request(), &CancellationToken::new())
        .unwrap();
    let other = if first.enabled_roots.contains(&jar("a")) {
        jar("b")
    } else {
        jar("a")
    };
    app.keep_isolation_mods_this_round(host.host, &[other])
        .unwrap();

    let step = app
        .answer_isolation_round(host.host, RoundAnswer::DidNotReproduce)
        .unwrap();
    assert!(matches!(step, IsolationStep::Contradiction(_)), "{step:?}");
}

#[test]
fn a_confirmation_that_reproduced_with_a_kept_mod_keeps_it_in_the_outcome() {
    let host = independent(&["a", "b", "c"]);
    let app = host.app();
    let first = app
        .begin_isolation(host.host, request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(names(&first.enabled), jars(&["a", "b"]));
    let IsolationStep::AwaitingAnswer(second) = app
        .answer_isolation_round(host.host, RoundAnswer::Reproduced)
        .unwrap()
    else {
        panic!("expected another round");
    };
    assert_eq!(names(&second.enabled), jars(&["a"]));
    let IsolationStep::AwaitingAnswer(confirmation) =
        app.pin_isolation_mods(host.host, &[jar("b")]).unwrap()
    else {
        panic!("expected a confirmation round");
    };
    assert_eq!(names(&confirmation.enabled), jars(&["a", "b"]));
    app.keep_isolation_mods_this_round(host.host, &[jar("c")])
        .unwrap();

    let IsolationStep::Complete(outcome) = app
        .answer_isolation_round(host.host, RoundAnswer::Reproduced)
        .unwrap()
    else {
        panic!("expected a result");
    };
    assert_eq!(names(&outcome.enabled), jars(&["a", "b", "c"]));
}

#[test]
fn pinning_during_a_complement_asks_the_new_subsets_history_does_not_answer() {
    let host = independent(&["a", "b", "c", "d", "e"]);
    let app = host.app();
    let mut step = IsolationStep::AwaitingAnswer(
        app.begin_isolation(host.host, request(), &CancellationToken::new())
            .unwrap(),
    );
    // Issue gone every time until the complement without `a` and `b` waits.
    loop {
        let IsolationStep::AwaitingAnswer(round) = step else {
            panic!("the search ended before the complement without a and b");
        };
        if names(&round.enabled) == jars(&["c", "d", "e"]) {
            break;
        }
        step = app
            .answer_isolation_round(host.host, RoundAnswer::DidNotReproduce)
            .unwrap();
    }
    step = app
        .answer_isolation_round(host.host, RoundAnswer::DidNotReproduce)
        .unwrap();
    assert!(
        matches!(&step, IsolationStep::AwaitingAnswer(round) if names(&round.enabled) == jars(&["a", "b", "d", "e"])),
        "{step:?}"
    );

    let IsolationStep::AwaitingAnswer(next) =
        app.pin_isolation_mods(host.host, &[jar("d")]).unwrap()
    else {
        panic!("expected a round after pinning");
    };
    // No earlier Issue gone round enabled `a` with `d` alone, so it is asked.
    assert_eq!(names(&next.enabled), jars(&["a", "d"]));
}

impl Imported {
    /// Records each jar in a recipe as installed from Modrinth, requiring the
    /// given catalog projects, as an imported pack's recipe does.
    fn recipe(&self, files: &[(&str, &[&str])]) {
        let files: Vec<serde_json::Value> = files
            .iter()
            .map(|(id, requires)| {
                serde_json::json!({
                    "logical_path": format!("mods/{id}.jar"), "hashes": [], "downloads": [],
                    "size": 1, "client": "required", "server": "required", "origin": "user_selected",
                    "identity": {"provider": "modrinth", "project_id": id, "version_id": format!("{id}1")},
                    "relations": requires.iter().map(|project| serde_json::json!({
                        "kind": "required", "target": {"project": {"project_id": project}}
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let path = self.root.join(".launcher/source/recipe.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            path,
            serde_json::to_vec(&serde_json::json!({
                "recipe_version": 1, "source_kind": "manual", "original_name": "Imported",
                "minecraft_version": "1.21.1", "loader": {"kind": "neo_forge", "version": "21.1.250"},
                "files": files, "override_layers": [], "provider_metadata": {"kind": "manual"},
            }))
            .unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn a_catalog_relation_no_jar_satisfies_is_not_missing_when_the_jar_declares_its_requirements() {
    let mut host = Imported::new();
    // Recorded as requiring a project by another catalog's id, which matches
    // no jar here although the library it means is installed.
    host.jar("farmersdelight", &[]);
    host.jar("alexsdelight", &["farmersdelight"]);
    host.fabric_jar("croptopia");
    host.recipe(&[
        ("farmersdelight", &[]),
        ("alexsdelight", &["398521"]),
        ("croptopia", &["306612"]),
    ]);
    let app = host.app();

    let plan = app.plan_isolation(host.host, &[]).unwrap();
    let missing: Vec<(&str, &str)> = plan
        .missing
        .iter()
        .map(|missing| {
            (
                missing.required_by_name.as_str(),
                missing.dependency.as_str(),
            )
        })
        .collect();
    assert_eq!(missing, [("croptopia.jar", "306612")]);
    let alexsdelight = plan
        .candidates
        .iter()
        .find(|candidate| candidate.root == jar("alexsdelight"))
        .unwrap();
    assert!(alexsdelight.closure.contains(&jar("farmersdelight")));
}
