//! What the mod browser's own action does.
//!
//! The browser row is the shortest path from "I need this mod" to having it, so
//! what its button says and what it invokes are both worth pinning down.

use crate::support;

use std::cell::RefCell;
use std::rc::Rc;

use ephervex_gui::ui::{AppWindow, GuiI18n, InstanceRow, ModRow, ModSearchRow, ServerRow, Theme};
use ephervex_i18n::{Arg, lookup, lookup_args};
use i_slint_backend_testing::{
    AccessibleRole, ElementHandle, TestingBackend, TestingBackendOptions,
};
use slint::platform::PointerEventButton;
use slint::{ComponentHandle, Image, Model, ModelRc, PhysicalSize, SharedString, VecModel};

#[test]
fn the_browser_row_installs_rather_than_offering_a_review() {
    let ui = window();
    let asked = record_installs(&ui);

    mod_browser(&ui, vec![result("utilitix", "UtilitiX")]);
    settle(&ui);

    install_buttons(&ui)
        .first()
        .expect("the row offers Install")
        .mock_single_click(PointerEventButton::Left);

    assert_eq!(
        asked.borrow().as_slice(),
        [("modrinth".to_owned(), "utilitix".to_owned())]
    );
}

/// Installing several mods is pressing several buttons, and a user who knows
/// what they want does not wait for each answer before asking for the next.
#[test]
fn every_install_pressed_in_a_row_reaches_the_backend() {
    let ui = window();
    let asked = record_installs(&ui);

    mod_browser(
        &ui,
        vec![
            result("utilitix", "UtilitiX"),
            result("jei", "Just Enough Items"),
            result("sodium", "Sodium"),
        ],
    );
    settle(&ui);

    // No settling between presses: nothing has answered yet, which is exactly
    // the case a single in-flight slot used to lose.
    for button in install_buttons(&ui) {
        button.mock_single_click(PointerEventButton::Left);
    }

    assert_eq!(
        asked
            .borrow()
            .iter()
            .map(|(_, project)| project.as_str())
            .collect::<Vec<_>>(),
        ["utilitix", "jei", "sodium"],
        "every press has to reach the backend, not only the last one"
    );
}

/// A result the instance already has is not something to install again.
#[test]
fn a_result_the_instance_already_has_is_marked_and_cannot_be_pressed() {
    let ui = window();
    let asked = record_installs(&ui);

    mod_browser(
        &ui,
        vec![
            ModSearchRow {
                installed: true,
                ..result("utilitix", "UtilitiX")
            },
            result("jei", "Just Enough Items"),
        ],
    );
    settle(&ui);

    assert_eq!(
        install_buttons(&ui).len(),
        1,
        "an installed result must not offer Install"
    );
    let installed =
        ElementHandle::find_by_accessible_label(&ui, &lookup("gui-mod-result-installed"))
            .next()
            .expect("an installed result says so");
    installed.mock_single_click(PointerEventButton::Left);

    assert!(
        asked.borrow().is_empty(),
        "an installed result's button must not act"
    );
}

/// A queued install is under way, so pressing it again would mean nothing.
#[test]
fn a_queued_result_says_so_and_cannot_be_pressed_again() {
    let ui = window();
    let asked = record_installs(&ui);

    mod_browser(
        &ui,
        vec![ModSearchRow {
            queued: true,
            ..result("utilitix", "UtilitiX")
        }],
    );
    settle(&ui);

    let queued = ElementHandle::find_by_accessible_label(&ui, &lookup("gui-mod-result-queued"))
        .next()
        .expect("a queued result says so");
    queued.mock_single_click(PointerEventButton::Left);

    assert!(asked.borrow().is_empty());
    assert!(
        install_buttons(&ui).is_empty(),
        "a queued result must not offer Install as well"
    );
}

/// What the controller puts on the host view when the catalog changes: the
/// submitted search is retired and the results with it.
fn switch_catalog(ui: &AppWindow, provider: &str) {
    support::update_host(ui, 0, |view| {
        view.browser_provider = provider.into();
        view.browser_submitted = SharedString::default();
        view.browser_results = ModelRc::new(VecModel::from(Vec::new()));
    });
}

fn search_input(ui: &AppWindow) -> ElementHandle {
    ElementHandle::find_by_element_id(ui, "ModBrowser::search-field")
        .next()
        .expect("search field")
        .query_descendants()
        .match_id("TextField::input")
        .find_first()
        .expect("search input")
}

/// Searching one catalog and finding nothing, the next thing a user does is
/// ask the other catalog for the same words.
#[test]
fn switching_catalogs_keeps_the_text_in_the_search_field() {
    let ui = window();
    let searched: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let record = Rc::clone(&searched);
    ui.on_search_mods(move |_kind, _instance, provider, text| {
        record
            .borrow_mut()
            .push((provider.to_string(), text.to_string()));
    });

    mod_browser(&ui, Vec::new());
    settle(&ui);
    search_input(&ui).set_accessible_value("LibX");
    settle(&ui);

    switch_catalog(&ui, "curseforge");
    settle(&ui);
    assert_eq!(
        search_input(&ui).accessible_value().as_deref(),
        Some("LibX"),
        "typed text survives a switch, submitted or not"
    );

    // Submitted on the new catalog, then switched back: the text the search
    // was submitted with stays as well.
    support::update_host(&ui, 0, |view| view.browser_submitted = "LibX".into());
    settle(&ui);
    switch_catalog(&ui, "modrinth");
    settle(&ui);
    assert_eq!(
        search_input(&ui).accessible_value().as_deref(),
        Some("LibX"),
        "the text also survives a switch in the other direction"
    );

    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-search"))
        .next()
        .expect("the Search button")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(
        searched.borrow().as_slice(),
        [("modrinth".to_owned(), "LibX".to_owned())],
        "Search runs the kept text on the catalog now chosen"
    );
}

/// The text a user typed after the last search is theirs, and a catalog
/// switch must not replace it with the text of that last search.
#[test]
fn switching_catalogs_keeps_text_typed_after_the_last_search() {
    let ui = window();
    mod_browser(&ui, Vec::new());
    support::update_host(&ui, 0, |view| view.browser_submitted = "jei".into());
    settle(&ui);

    search_input(&ui).set_accessible_value("jei fabric");
    switch_catalog(&ui, "curseforge");
    settle(&ui);

    assert_eq!(
        search_input(&ui).accessible_value().as_deref(),
        Some("jei fabric")
    );
}

/// The managed list is where a mod's catalog is now stated, in that catalog's
/// own color, so the row has to carry which one it is.
#[test]
fn a_managed_mod_names_the_catalog_it_came_from() {
    let ui = window();
    mod_browser(&ui, Vec::new());
    support::set_mods(&ui, ModelRc::new(VecModel::from(vec![managed_mod()])));
    settle(&ui);

    assert!(
        ElementHandle::find_by_accessible_label(&ui, &lookup("gui-provider-modrinth"))
            .any(|element| element.size().width > 0.0),
        "a Modrinth mod has to say so where it is listed"
    );
}

/// Where a row's badges, its switch and its bin sit relative to each other.
///
/// Layout rather than behavior, and asserted because reading the markup does
/// not tell you: a badge placed in the title column rides on however long the
/// title is, so it lands in a different place on every row. The badges, the
/// switch and the bin belong to the row's own trailing columns, in that order.
#[test]
fn a_rows_badge_trails_its_title_and_comes_before_the_switch_and_bin() {
    let ui = window();
    instance_mods_with(&ui, hand_placed_mod());

    let badge = ElementHandle::find_by_accessible_label(&ui, "Added by hand")
        .find(|element| element.size().width > 0.0)
        .expect("the row says who put the file there");
    let bin = ElementHandle::find_by_accessible_label(
        &ui,
        &lookup_args("gui-delete-mod", [("value", Arg::from("UtilitiX"))]),
    )
    .find(|element| element.size().width > 0.0)
    .expect("a hand-placed row offers the bin");

    let badge_middle = badge.absolute_position().y + badge.size().height / 2.0;
    let bin_middle = bin.absolute_position().y + bin.size().height / 2.0;
    assert!(
        (badge_middle - bin_middle).abs() < bin.size().height / 2.0,
        "the badge and the bin are on one line"
    );
    assert!(
        badge.absolute_position().x + badge.size().width <= bin.absolute_position().x,
        "the badge sits before the bin"
    );

    let title = ElementHandle::find_by_accessible_label(&ui, "UtilitiX")
        .find(|element| element.size().width > 0.0);
    if let Some(title) = title {
        assert!(
            badge.absolute_position().x > title.absolute_position().x,
            "the badge trails the title rather than preceding it"
        );
    }
}

/// The Mods tab with one given mod and nothing else open.
fn instance_mods_with(ui: &AppWindow, mod_row: ModRow) {
    mod_browser(ui, Vec::new());
    support::set_mods(ui, ModelRc::new(VecModel::from(vec![mod_row])));
    ui.set_modal("".into());
    settle(ui);
}

/// Turning a mod off to see whether the crash goes away is why this launcher
/// exists, and for a long time only a server's list offered it.
#[test]
fn an_instances_mod_row_offers_the_switch_its_servers_row_already_has() {
    let ui = window();
    let flipped = record_toggles(&ui);
    instance_mods(&ui, idle_instance());

    switch(&ui)
        .expect("the row offers the switch")
        .mock_single_click(PointerEventButton::Left);

    assert_eq!(
        flipped.borrow().as_slice(),
        [(
            "client".to_owned(),
            "mods/utilitix-1.21.1-1.13.2.jar".to_owned(),
            false
        )],
        "the switch has to reach the instance's own mods, not a server's"
    );
}

/// Toggling a mod off moves its jar aside rather than touching a file the
/// running loader has open, so it is allowed whether the instance is running
/// or not, just like deleting and restoring one.
#[test]
fn the_mod_switch_stays_available_while_the_instance_is_running() {
    let ui = window();
    let flipped = record_toggles(&ui);
    instance_mods(
        &ui,
        InstanceRow {
            can_kill: true,
            can_launch: false,
            state: "Running".into(),
            state_kind: "running".into(),
            ..idle_instance()
        },
    );

    switch(&ui)
        .expect("the row offers the switch")
        .mock_single_click(PointerEventButton::Left);

    assert_eq!(
        flipped.borrow().as_slice(),
        [(
            "client".to_owned(),
            "mods/utilitix-1.21.1-1.13.2.jar".to_owned(),
            false
        )],
        "a press while the game is running must still reach the backend"
    );
}

/// The one mod row's own switch.
fn switch(ui: &AppWindow) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(
        ui,
        &lookup_args("gui-mod-loads", [("value", Arg::from("UtilitiX"))]),
    )
    .find(|element| element.size().width > 0.0)
}

fn record_toggles(ui: &AppWindow) -> Rc<RefCell<Vec<(String, String, bool)>>> {
    let flipped: Rc<RefCell<Vec<(String, String, bool)>>> = Rc::default();
    let recorded = Rc::clone(&flipped);
    ui.on_set_mod_enabled(move |kind, _host, path, enabled, _alone| {
        recorded
            .borrow_mut()
            .push((kind.to_string(), path.to_string(), enabled));
    });
    flipped
}

/// The instance workspace's Mods tab, showing one managed mod.
fn instance_mods(ui: &AppWindow, instance: InstanceRow) {
    mod_browser(ui, Vec::new());
    support::show_client(ui, instance, "Mods");
    support::set_mods(ui, ModelRc::new(VecModel::from(vec![managed_mod()])));
    ui.set_modal("".into());
    settle(ui);
}

/// An instance sitting there with nothing running.
fn idle_instance() -> InstanceRow {
    InstanceRow {
        snapshot_deletion_note: "Deleting files also deletes 2 retained snapshots.".into(),
        id: "repro-client".into(),
        name: "Repro".into(),
        minecraft: "1.21.1".into(),
        loader: "NeoForge 21.1.72".into(),
        loader_kind: "neoforge".into(),
        storage: lookup("gui-temporary").into(),
        storage_kind: "temporary".into(),
        source: "Created here".into(),
        path: "/tmp/ephervex/instances/repro".into(),
        updated: "just now".into(),
        linked_servers: 0,
        stoppable_linked_servers: 0,
        unstoppable_linked_servers: 0,
        mods: 1,
        needs_attention: false,
        state: "Idle".into(),
        state_kind: "idle".into(),
        can_launch: true,
        can_kill: false,
        connect_server_id: SharedString::default(),
        connect_server_name: SharedString::default(),
        connect_reason: SharedString::default(),
        can_connect: false,
        creating_server_detail: SharedString::default(),
        creating_server_progress: 0.0,
        creating_server_indeterminate: false,
        restart_stage: SharedString::default(),
        can_restart: false,
        paired_server_id: SharedString::default(),
        paired_server_name: SharedString::default(),
        pair_start_together: false,
        pair_starting: false,
        favorite: false,
        group_id: slint::SharedString::default(),
        group_name: slint::SharedString::default(),
        group_index: 0,
        group_tone: 0,
        icon_slot: -1,
        problems: 0,
        state_line: "".into(),
        last_run: "".into(),
        open: false,
        ..InstanceRow::default()
    }
}

/// Both controls sit on one line under the badges, so a reader looks in one
/// place for the two things a row can have done to it. The switch used to ride
/// on the title, where it landed in a different column on every card.
#[test]
fn the_switch_and_the_bin_share_the_rows_trailing_column() {
    let ui = window();
    instance_mods_with(&ui, hand_placed_mod());

    let switch = ElementHandle::find_by_accessible_label(
        &ui,
        &lookup_args("gui-mod-loads", [("value", Arg::from("UtilitiX"))]),
    )
    .find(|element| element.size().width > 0.0)
    .expect("the row offers the switch");
    let bin = ElementHandle::find_by_accessible_label(
        &ui,
        &lookup_args("gui-delete-mod", [("value", Arg::from("UtilitiX"))]),
    )
    .find(|element| element.size().width > 0.0)
    .expect("a hand-placed row offers the bin");
    let badge = ElementHandle::find_by_accessible_label(&ui, "Added by hand")
        .find(|element| element.size().width > 0.0)
        .expect("the row says who put the file there");

    // Same line: their centers agree vertically within half a control.
    let switch_middle = switch.absolute_position().y + switch.size().height / 2.0;
    let bin_middle = bin.absolute_position().y + bin.size().height / 2.0;
    assert!(
        (switch_middle - bin_middle).abs() < bin.size().height / 2.0,
        "switch center {switch_middle} and bin center {bin_middle} are not one line"
    );
    assert!(
        switch.absolute_position().x < bin.absolute_position().x,
        "the switch sits before the bin"
    );
    assert!(
        badge.absolute_position().x < switch.absolute_position().x,
        "both controls trail the badges"
    );
}

/// A pack's mod can be put aside, and the row stays so it can come back. That
/// is what keeps the bin from being a one-way door.
#[test]
fn a_deleted_pack_mod_keeps_its_row_and_offers_to_come_back() {
    let ui = window();
    let restored: Rc<RefCell<Vec<String>>> = Rc::default();
    let sink = Rc::clone(&restored);
    ui.on_restore_mod_file(move |_kind, _host, path| sink.borrow_mut().push(path.to_string()));

    mod_browser(&ui, Vec::new());
    support::set_mods(
        &ui,
        ModelRc::new(VecModel::from(vec![ModRow {
            origin: "From pack".into(),
            origin_kind: "pack".into(),
            deleted: true,
            can_delete_file: true,
            can_remove: false,
            ..managed_mod()
        }])),
    );
    settle(&ui);

    assert!(
        ElementHandle::find_by_accessible_label(&ui, &lookup("gui-mod-file-deleted"))
            .any(|element| element.size().width > 0.0),
        "a deleted mod has to say so rather than look installed"
    );

    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-restore-mod"))
        .find(|element| element.size().width > 0.0)
        .expect("a deleted pack mod offers to come back")
        .invoke_accessible_default_action();
    settle(&ui);

    assert_eq!(
        restored.borrow().as_slice(),
        ["mods/utilitix-1.21.1-1.13.2.jar".to_owned()]
    );
}

/// A jar the user put in `mods/` themselves and no catalog has recognized.
///
/// One badge rather than two, which is what makes the column testable: with a
/// catalog badge beside it neither pill is centered on the bin, only the pair
/// is.
fn hand_placed_mod() -> ModRow {
    ModRow {
        origin: "Added by hand".into(),
        origin_kind: "hand-placed".into(),
        provider: lookup("gui-mod-provider-unknown").into(),
        provider_kind: SharedString::default(),
        can_delete_file: true,
        can_remove: false,
        can_change_version: false,
        can_update: false,
        ..managed_mod()
    }
}

/// The Install buttons on screen, one handle each.
///
/// Filtered by role because a button's own label and the label of the text
/// inside it both answer to the same search, and a press dispatched twice at
/// one place would look like two presses.
fn install_buttons(ui: &AppWindow) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, &lookup("gui-install"))
        .filter(|element| {
            element.size().width > 0.0 && element.accessible_role() == Some(AccessibleRole::Button)
        })
        .collect()
}

fn record_installs(ui: &AppWindow) -> Rc<RefCell<Vec<(String, String)>>> {
    let asked: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let record = Rc::clone(&asked);
    ui.on_install_from_browser(move |_kind, _instance, provider, project| {
        record
            .borrow_mut()
            .push((provider.to_string(), project.to_string()));
    });
    asked
}

fn mod_browser(ui: &AppWindow, results: Vec<ModSearchRow>) {
    support::show_client(
        ui,
        InstanceRow {
            id: "repro-client".into(),
            ..InstanceRow::default()
        },
        "Mods",
    );
    support::update_host(ui, 0, |view| {
        view.browser_provider = "modrinth".into();
        view.browser_results = ModelRc::new(VecModel::from(results));
    });
    ui.set_add_mods_host(0);
    ui.set_modal("add-mods".into());
}

fn result(project: &str, title: &str) -> ModSearchRow {
    ModSearchRow {
        project_id: project.into(),
        title: title.into(),
        description: "Nice to have items, blocks, and other features.".into(),
        author: "MelanX".into(),
        note: "Compatible".into(),
        downloads: SharedString::default(),
        icon: Image::default(),
        installed: false,
        queued: false,
        server_support: SharedString::default(),
        blocked_reason: SharedString::default(),
    }
}

/// What the catalog says about how often a project was downloaded sits in the
/// result's meta line, and a project it says nothing about shows no figure.
#[test]
fn a_result_shows_the_download_count_the_catalog_reports() {
    let ui = window();
    let mut counted = result("utilitix", "UtilitiX");
    counted.downloads = "1.2M downloads".into();
    mod_browser(&ui, vec![counted, result("plain", "Plain")]);
    settle(&ui);

    let meta = |text: &str| {
        ElementHandle::find_by_accessible_label(&ui, text).any(|element| element.size().width > 0.0)
    };
    assert!(meta("by MelanX | Compatible | 1.2M downloads"));
    assert!(meta("by MelanX | Compatible"));
}

fn managed_mod() -> ModRow {
    ModRow {
        project_id: "utilitix".into(),
        logical_path: "mods/utilitix-1.21.1-1.13.2.jar".into(),
        title: "UtilitiX".into(),
        file_name: "utilitix-1.21.1-1.13.2.jar".into(),
        version: "1.13.2".into(),
        version_known: true,
        provider: lookup("gui-provider-modrinth").into(),
        provider_kind: "modrinth".into(),
        origin: "Chosen here".into(),
        origin_kind: "user".into(),
        compatibility: "1.21.1 | NeoForge".into(),
        author: "MelanX".into(),
        icon: Image::default(),
        enabled: true,
        deleted: false,
        pack_owned: false,
        can_manage: true,
        can_change_version: true,
        can_update: true,
        can_remove: true,
        can_delete_file: false,
        restriction: SharedString::default(),
        suspect_reason: SharedString::default(),
        suspect_confidence: SharedString::default(),
        pending: false,
    }
}

fn settle(ui: &AppWindow) {
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render");
}

fn window() -> AppWindow {
    slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
        renderer_name: Some("software".into()),
        mock_time: true,
        threading: false,
    })))
    .expect("testing backend");
    let ui = AppWindow::new().expect("window");
    install_i18n(&ui);
    ui.window().set_size(PhysicalSize::new(1480, 900));
    ui.show().expect("show");
    ui
}

fn install_i18n(ui: &AppWindow) {
    let global = ui.global::<GuiI18n>();
    global.on_text(|id| lookup(id.as_str()).into());
    global.on_count(|id, count| {
        lookup_args(id.as_str(), [("count", Arg::Count(i64::from(count)))]).into()
    });
    global.on_value(|id, value| {
        lookup_args(id.as_str(), [("value", Arg::from(value.to_string()))]).into()
    });
    global.on_values(|id, first, second| {
        lookup_args(
            id.as_str(),
            [
                ("first", Arg::from(first.to_string())),
                ("second", Arg::from(second.to_string())),
            ],
        )
        .into()
    });
}

// -- a server's browser ---------------------------------------------------

/// The server and the projects each confirmed install named.
type ConfirmedInstalls = Vec<(String, Vec<String>)>;

/// A stopped, installed server on a modded loader.
fn modded_server() -> ServerRow {
    ServerRow {
        id: "repro-server".into(),
        name: "Repro Server".into(),
        installed: true,
        loader_kind: "neoforge".into(),
        state: "Stopped".into(),
        state_kind: "stopped".into(),
        ..ServerRow::default()
    }
}

fn server_browser(ui: &AppWindow, row: ServerRow, results: Vec<ModSearchRow>) {
    support::show_server(ui, row, "Mods");
    support::update_host(ui, 0, |view| {
        view.browser_provider = "modrinth".into();
        view.browser_results = ModelRc::new(VecModel::from(results));
    });
    ui.set_add_mods_host(0);
    ui.set_modal("add-mods".into());
    settle(ui);
}

fn search_buttons(ui: &AppWindow) -> usize {
    ElementHandle::find_by_accessible_label(ui, &lookup("gui-search"))
        .filter(|element| {
            element.size().width > 0.0 && element.accessible_role() == Some(AccessibleRole::Button)
        })
        .count()
}

#[test]
fn a_servers_mods_surface_offers_the_catalog_browser() {
    let ui = window();
    server_browser(&ui, modded_server(), vec![result("utilitix", "UtilitiX")]);

    assert_eq!(search_buttons(&ui), 1, "the server can search a catalog");
    assert_eq!(install_buttons(&ui).len(), 1);
}

/// Whether the Mods tab offers to add mods.
fn offers_add_mods(ui: &AppWindow) -> bool {
    ElementHandle::find_by_accessible_label(ui, &lookup("gui-add-mods"))
        .any(|element| element.size().width > 0.0)
}

#[test]
fn a_vanilla_server_cannot_add_mods_from_a_catalog() {
    let ui = window();
    support::show_server(
        &ui,
        ServerRow {
            loader_kind: "vanilla".into(),
            ..modded_server()
        },
        "Mods",
    );
    settle(&ui);

    assert!(!offers_add_mods(&ui));
}

#[test]
fn a_server_that_is_not_installed_cannot_add_mods_from_a_catalog() {
    let ui = window();
    support::show_server(
        &ui,
        ServerRow {
            installed: false,
            ..modded_server()
        },
        "Mods",
    );
    settle(&ui);

    assert!(!offers_add_mods(&ui));
}

#[test]
fn a_modded_server_offers_to_add_mods_and_that_opens_the_catalog_dialog() {
    let ui = window();
    support::show_server(&ui, modded_server(), "Mods");
    settle(&ui);
    assert!(offers_add_mods(&ui));
    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-add-mods"))
        .find(|element| {
            element.size().width > 0.0 && element.accessible_role() == Some(AccessibleRole::Button)
        })
        .expect("the Add mods button")
        .invoke_accessible_default_action();
    settle(&ui);
    assert_eq!(ui.get_modal(), "add-mods");
    assert_eq!(ui.get_add_mods_host(), 0);
    assert_eq!(search_buttons(&ui), 1, "the dialog searches a catalog");
}

#[test]
fn a_client_offers_to_add_mods() {
    let ui = window();
    support::show_client(&ui, idle_instance(), "Mods");
    settle(&ui);
    assert!(offers_add_mods(&ui));
}

#[test]
fn a_servers_install_names_the_server_and_not_a_client() {
    let ui = window();
    let asked: Rc<RefCell<Vec<(String, String, String)>>> = Rc::default();
    let record = Rc::clone(&asked);
    ui.on_install_from_browser(move |kind, id, _provider, project| {
        record
            .borrow_mut()
            .push((kind.to_string(), id.to_string(), project.to_string()));
    });
    server_browser(&ui, modded_server(), vec![result("utilitix", "UtilitiX")]);

    install_buttons(&ui)
        .first()
        .expect("the row offers Install")
        .mock_single_click(PointerEventButton::Left);

    assert_eq!(
        asked.borrow().as_slice(),
        [(
            "server".to_owned(),
            "repro-server".to_owned(),
            "utilitix".to_owned()
        )]
    );
}

#[test]
fn a_result_with_no_stated_server_side_carries_a_question_mark_that_says_so() {
    let ui = window();
    server_browser(
        &ui,
        modded_server(),
        vec![ModSearchRow {
            server_support: "unknown".into(),
            ..result("utilitix", "UtilitiX")
        }],
    );

    assert!(
        ElementHandle::find_by_accessible_label(&ui, &lookup("gui-mod-server-support-unstated"))
            .any(|element| element.size().width > 0.0),
        "the badge has an accessible label"
    );
    assert_eq!(
        install_buttons(&ui).len(),
        1,
        "an unstated side is still installable, after a confirmation"
    );
}

#[test]
fn a_result_whose_server_side_is_stated_carries_no_badge() {
    let ui = window();
    server_browser(&ui, modded_server(), vec![result("utilitix", "UtilitiX")]);

    assert!(
        !ElementHandle::find_by_accessible_label(&ui, &lookup("gui-mod-server-support-unstated"))
            .any(|element| element.size().width > 0.0)
    );
    assert!(
        !ElementHandle::find_by_accessible_label(&ui, &lookup("gui-mod-client-only"))
            .any(|element| element.size().width > 0.0)
    );
}

#[test]
fn a_client_only_result_is_marked_and_its_install_cannot_be_pressed() {
    let ui = window();
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let record = Rc::clone(&asked);
    ui.on_install_from_browser(move |_, _, _, project| {
        record.borrow_mut().push(project.to_string());
    });
    server_browser(
        &ui,
        modded_server(),
        vec![ModSearchRow {
            server_support: "client-only".into(),
            blocked_reason: lookup("gui-hint-mod-client-only").into(),
            ..result("sodium", "Sodium")
        }],
    );

    assert!(
        ElementHandle::find_by_accessible_label(&ui, &lookup("gui-mod-client-only"))
            .any(|element| element.size().width > 0.0),
        "the row says the mod is client only"
    );
    install_buttons(&ui)
        .first()
        .expect("the row still shows Install")
        .mock_single_click(PointerEventButton::Left);
    assert!(
        asked.borrow().is_empty(),
        "a client-only mod is never installed"
    );
}

/// A result's server-support badge sits over its Install button, in the
/// row's trailing column, the way a managed mod's badges sit over its bin.
#[test]
fn a_results_server_support_badge_sits_above_its_install_button() {
    let ui = window();
    for (support, label) in [
        ("client-only", lookup("gui-mod-client-only")),
        ("unknown", lookup("gui-mod-server-support-unstated")),
    ] {
        server_browser(
            &ui,
            modded_server(),
            vec![ModSearchRow {
                server_support: support.into(),
                ..result("utilitix", "UtilitiX")
            }],
        );

        let badge = ElementHandle::find_by_accessible_label(&ui, &label)
            .find(|element| element.size().width > 0.0)
            .expect("the row carries the badge");
        let buttons = install_buttons(&ui);
        let button = buttons.first().expect("the row shows Install");

        assert!(
            button.absolute_position().y >= badge.absolute_position().y + badge.size().height,
            "{support}: the badge is above the button"
        );
        let badge_right = badge.absolute_position().x + badge.size().width;
        let button_right = button.absolute_position().x + button.size().width;
        assert!(
            (badge_right - button_right).abs() < 1.0,
            "{support}: the badge ends where the button ends, at {badge_right} and {button_right}"
        );
    }
}

/// The missing-key notice takes the user to where the key is entered, from a
/// client's browser and a server's alike, even though leaving the workspace
/// takes the notice's own button away.
#[test]
fn the_missing_key_notice_opens_the_provider_settings() {
    let ui = window();
    support::follow_workspace_close(&ui);
    let missing_key = |view: &mut ephervex_gui::ui::HostView| {
        view.browser_provider = "curseforge".into();
        view.browser_notice = "CurseForge needs an API key, and none is configured.".into();
    };

    for server in [false, true] {
        if server {
            server_browser(&ui, modded_server(), Vec::new());
        } else {
            mod_browser(&ui, Vec::new());
        }
        support::update_host(&ui, 0, missing_key);
        ui.set_settings_tab("General".into());
        settle(&ui);

        shown_text(&ui, "gui-open-providers-settings").mock_single_click(PointerEventButton::Left);
        settle(&ui);

        let host = if server { "server" } else { "client" };
        assert!(ui.get_settings_open(), "a {host}'s notice opens Settings");
        assert_eq!(
            ui.get_settings_tab(),
            "Providers & APIs",
            "a {host}'s notice opens the providers"
        );
        assert!(
            ui.get_workspace_open(),
            "a {host}'s workspace stays open behind the settings for Back"
        );
    }
}

/// The rows above the results and the result cards share one left and one
/// right edge, inset enough that a hard shadow stays inside the panel.
#[test]
fn the_browsers_rows_share_their_edges_with_the_result_cards() {
    let ui = window();
    for (server, count) in [(false, 1), (false, 12), (true, 1), (true, 12)] {
        let results = (0..count)
            .map(|index| result(&format!("mod-{index}"), "UtilitiX"))
            .collect();
        if server {
            server_browser(&ui, modded_server(), results);
        } else {
            mod_browser(&ui, results);
        }
        for scale in [1.0, 1.25] {
            ui.global::<Theme>().set_text_scale(scale);
            settle(&ui);
            let case = format!("server: {server}, results: {count}, scale: {scale}");
            assert_browser_edges(&ui, server, &case);
        }
    }
}

fn assert_browser_edges(ui: &AppWindow, server: bool, case: &str) {
    let edges = |element: &ElementHandle| {
        let left = element.absolute_position().x;
        (left, left + element.size().width)
    };
    let (content_left, content_right) = edges(&first_shown(
        ElementHandle::find_by_element_type_name(ui, "ModBrowser"),
        case,
    ));
    let theme = ui.global::<Theme>();
    let left = content_left + theme.get_lift_room();
    let right = content_right - theme.get_shadow_room();
    let close = |a: f32, b: f32| (a - b).abs() < 0.5;

    let cards = ElementHandle::find_by_element_id(ui, "ModBrowser::card").collect::<Vec<_>>();
    assert!(!cards.is_empty(), "{case}: no result cards");
    for card in &cards {
        let (card_left, card_right) = edges(card);
        assert!(
            close(card_left, left) && close(card_right, right),
            "{case}: a card spans {card_left}..{card_right}, not {left}..{right}"
        );
    }

    let caption = lookup(if server {
        "gui-server-catalog-compatibility"
    } else {
        "gui-catalog-compatibility"
    });
    let caption_left = edges(&first_shown(
        ElementHandle::find_by_accessible_label(ui, &caption),
        case,
    ))
    .0;
    assert!(
        close(caption_left, left),
        "{case}: the caption starts at {caption_left}, not {left}"
    );

    let field_left = edges(&first_shown(
        ElementHandle::find_by_element_id(ui, "ModBrowser::search-field"),
        case,
    ))
    .0;
    assert!(
        close(field_left, left),
        "{case}: the search field starts at {field_left}, not {left}"
    );

    let search = lookup("gui-search");
    let button_right = edges(&first_shown(
        ElementHandle::find_by_accessible_label(ui, &search)
            .filter(|element| element.accessible_role() == Some(AccessibleRole::Button)),
        case,
    ))
    .1;
    assert!(
        close(button_right, right),
        "{case}: the Search button ends at {button_right}, not {right}"
    );

    let box_right = edges(&first_shown(
        ElementHandle::find_by_element_id(ui, "ModBrowser::page-size"),
        case,
    ))
    .1;
    assert!(
        close(box_right, right),
        "{case}: the Results box ends at {box_right}, not {right}"
    );
}

/// A failed "Load more" keeps the results, so the notice has to make room for
/// every line it wraps to.
#[test]
fn a_wrapped_notice_ends_above_the_result_cards() {
    let ui = window();
    mod_browser(&ui, vec![result("utilitix", "UtilitiX")]);
    support::update_host(&ui, 0, |view| {
        view.browser_notice = "The key may be invalid or no longer authorized. "
            .repeat(12)
            .into();
    });
    for scale in [1.0, 1.25] {
        ui.global::<Theme>().set_text_scale(scale);
        settle(&ui);

        let notice = first_shown(
            ElementHandle::find_by_element_id(&ui, "ModBrowser::notice"),
            "notice",
        );
        let card = first_shown(
            ElementHandle::find_by_element_id(&ui, "ModBrowser::card"),
            "card",
        );
        let bottom = notice.absolute_position().y + notice.size().height;
        assert!(
            bottom <= card.absolute_position().y,
            "scale {scale}: the notice ends at {bottom}, below the first card's top at {}",
            card.absolute_position().y
        );
    }
}

#[test]
fn a_search_with_no_matches_centers_the_empty_state_in_the_free_space() {
    let ui = window();
    mod_browser(&ui, Vec::new());
    support::update_host(&ui, 0, |view| {
        view.browser_ran = true;
        view.browser_next_offset = -1;
    });
    settle(&ui);

    let search = first_shown(
        ElementHandle::find_by_element_id(&ui, "ModBrowser::search-field"),
        "search field",
    );
    let browser = first_shown(
        ElementHandle::find_by_element_type_name(&ui, "ModBrowser"),
        "browser",
    );
    let empty = lookup("gui-no-mod-results");
    let title = first_shown(
        ElementHandle::find_by_accessible_label(&ui, &empty),
        "empty state title",
    );
    let top = search.absolute_position().y + search.size().height;
    let bottom = browser.absolute_position().y + browser.size().height;
    let middle = title.absolute_position().y + title.size().height / 2.0;
    assert!(
        (middle - f32::midpoint(top, bottom)).abs() < (bottom - top) / 6.0,
        "the title sits at {middle}, not in the middle of {top}..{bottom}"
    );
}

fn first_shown(mut elements: impl Iterator<Item = ElementHandle>, case: &str) -> ElementHandle {
    elements
        .find(|element| element.size().width > 0.0)
        .expect(case)
}

/// The one element showing this text.
fn shown_text(ui: &AppWindow, id: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, &lookup(id))
        .find(|element| element.size().width > 0.0)
        .expect(id)
}

/// The badge sits at the window's trailing edge when the browser does, so
/// what it says on hover opens toward the row rather than off the window.
#[test]
fn a_support_badges_explanation_stays_inside_the_window() {
    let ui = window();
    server_browser(
        &ui,
        modded_server(),
        vec![ModSearchRow {
            server_support: "unknown".into(),
            ..result("utilitix", "UtilitiX")
        }],
    );
    let label = lookup("gui-mod-server-support-unstated");
    let badge = ElementHandle::find_by_accessible_label(&ui, &label)
        .find(|element| element.size().width > 0.0)
        .expect("the row carries the badge");
    let (at, size) = (badge.absolute_position(), badge.size());

    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(
                at.x + size.width / 2.0,
                at.y + size.height / 2.0,
            ),
        });
    settle(&ui);

    let explanation = ElementHandle::find_by_accessible_label(&ui, &label)
        .find(|element| {
            element.size().width > 0.0
                && element.absolute_position().x + element.size().width <= at.x
        })
        .expect("hovering the badge explains it beside the badge");
    let window = ui.window().size().to_logical(ui.window().scale_factor());
    assert!(explanation.absolute_position().x >= 0.0);
    assert!(
        explanation.absolute_position().x + explanation.size().width <= window.width,
        "the explanation ends inside the window"
    );
}

#[test]
fn the_servers_browser_offers_the_incompatible_toggle_and_a_clients_does_not() {
    let ui = window();
    let toggled: Rc<RefCell<Vec<(String, String, bool)>>> = Rc::default();
    let record = Rc::clone(&toggled);
    ui.on_set_mod_include_incompatible(move |kind, id, on| {
        record
            .borrow_mut()
            .push((kind.to_string(), id.to_string(), on));
    });
    server_browser(&ui, modded_server(), Vec::new());

    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-show-incompatible-mods"))
        .find(|element| element.size().width > 0.0)
        .expect("the server's browser offers the toggle")
        .invoke_accessible_default_action();

    assert_eq!(
        toggled.borrow().as_slice(),
        [("server".to_owned(), "repro-server".to_owned(), true)]
    );

    mod_browser(&ui, Vec::new());
    settle(&ui);
    assert!(
        !ElementHandle::find_by_accessible_label(&ui, &lookup("gui-show-incompatible-mods"))
            .any(|element| element.size().width > 0.0),
        "a client's browser is unchanged"
    );
}

#[test]
fn a_server_confirmation_names_each_mod_whose_server_side_was_not_stated() {
    let ui = window();
    let asked: Rc<RefCell<ConfirmedInstalls>> = Rc::default();
    let record = Rc::clone(&asked);
    ui.on_install_server_mod(move |server, _provider, _project, _version, ids| {
        record.borrow_mut().push((
            server.to_string(),
            ids.iter().map(|id| id.to_string()).collect(),
        ));
    });
    server_browser(&ui, modded_server(), Vec::new());
    ui.set_mod_plan_kind("server".into());
    ui.set_mod_plan_instance("repro-server".into());
    ui.set_mod_plan_provider("modrinth".into());
    ui.set_mod_plan_project("utilitix".into());
    ui.set_mod_plan_title("UtilitiX".into());
    ui.set_mod_plan_install_count(2);
    ui.set_mod_plan_unstated(ModelRc::new(VecModel::from(vec![
        SharedString::from("Quiet Library"),
        SharedString::from("Silent Helper"),
    ])));
    ui.set_mod_plan_unstated_ids(ModelRc::new(VecModel::from(vec![
        SharedString::from("quiet-library"),
        SharedString::from("silent-helper"),
    ])));
    ui.set_mod_plan_client_only(ModelRc::new(VecModel::from(vec![SharedString::from(
        "Screen Helper says it does not run on a server, but UtilitiX needs it.",
    )])));
    ui.set_mod_plan_restart_note(lookup("gui-server-mod-plan-restart").into());
    ui.set_modal("mod-plan".into());
    settle(&ui);

    for text in [
        "- Quiet Library",
        "- Silent Helper",
        "Screen Helper says it does not run on a server, but UtilitiX needs it.",
        &lookup("gui-server-mod-plan-restart"),
    ] {
        assert!(
            ElementHandle::find_by_element_type_name(&ui, "Text")
                .any(|element| element.accessible_label().as_deref() == Some(text)),
            "the confirmation shows {text}"
        );
    }

    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-install-required"))
        .find(|element| element.size().width > 0.0)
        .expect("the confirmation installs")
        .mock_single_click(PointerEventButton::Left);

    assert_eq!(
        asked.borrow().as_slice(),
        [(
            "repro-server".to_owned(),
            vec!["quiet-library".to_owned(), "silent-helper".to_owned()]
        )],
        "the mods the dialog named are the ones confirmed"
    );
}
