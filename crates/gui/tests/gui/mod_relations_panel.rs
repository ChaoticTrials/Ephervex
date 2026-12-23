//! What a mod's own page says about its place among the others.
//!
//! The warning dialogs are derived from these edges, so a reader who wants to
//! check why disabling one library took three mods with it has to be able to
//! open each of them and see the relation that said so.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ephervex_gui::ui::{AppWindow, GuiI18n, ModVersionRow, RelationRow, Theme};
use ephervex_i18n::{Arg, lookup, lookup_args};
use i_slint_backend_testing::{
    AccessibleRole, ElementHandle, TestingBackend, TestingBackendOptions, mock_elapsed_time,
};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, ModelRc, PhysicalSize, VecModel};

fn row(name: &str, kind: &str, state: &str) -> RelationRow {
    RelationRow {
        name: name.into(),
        provider: String::new().into(),
        project_id: String::new().into(),
        presence: match state {
            "" => "installed",
            "gui-mod-relation-disabled" => "disabled",
            _ => "absent",
        }
        .into(),
        kind: lookup(kind).into(),
        state: if state.is_empty() {
            String::new().into()
        } else {
            lookup(state).into()
        },
        attention: !state.is_empty(),
    }
}

fn rows(entries: &[RelationRow]) -> ModelRc<RelationRow> {
    ModelRc::new(VecModel::from(entries.to_vec()))
}

/// A declaration the catalog has since named, with the project it is about.
fn named_row(title: &str, project_id: &str, state: &str) -> RelationRow {
    RelationRow {
        provider: "modrinth".into(),
        project_id: project_id.into(),
        ..row(title, "gui-mod-relation-required", state)
    }
}

/// The page of a mod that needs a library and is needed by another mod.
fn managing_a_mod(ui: &AppWindow) {
    ui.set_mod_action_path("mods/SkyblockBuilder.jar".into());
    ui.set_mod_action_name("Skyblock Builder".into());
    ui.set_mod_action_requires(rows(&[row("LibX", "gui-mod-relation-required", "")]));
    ui.set_mod_action_required_by(rows(&[row(
        "Sky GUIs",
        "gui-mod-relation-required",
        "gui-mod-relation-disabled",
    )]));
    ui.set_modal("mod-manage".into());
}

fn visible(ui: &AppWindow, text: &str) -> bool {
    ElementHandle::find_by_accessible_label(ui, text)
        .next()
        .is_some()
}

#[test]
fn both_directions_are_named_with_what_the_relation_said() {
    let ui = window();
    managing_a_mod(&ui);

    assert!(visible(&ui, &lookup("gui-mod-requires")));
    assert!(visible(&ui, &lookup("gui-mod-required-by")));
    assert!(visible(&ui, "LibX"), "what this mod needs is not named");
    assert!(visible(&ui, "Sky GUIs"), "what needs this mod is not named");
    assert!(
        visible(&ui, &lookup("gui-mod-relation-required")),
        "a relation without its kind cannot be told from an optional one"
    );
}

/// A mod whose releases could not be listed, as on a host whose loader
/// cannot load mods, keeps its page together under its name rather than
/// spreading the few lines it has over the dialog's height.
#[test]
fn a_page_without_releases_keeps_its_lines_together() {
    let ui = window();
    managing_a_mod(&ui);
    let notice = lookup("error-mod-loader-cannot-host-mods");
    ui.set_mod_action_notice(notice.clone().into());
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render");

    let shown = |text: &str| {
        ElementHandle::find_by_accessible_label(&ui, text)
            .find(|element| element.size().width > 0.0)
            .expect(text)
    };
    let notice = shown(&notice);
    let requires = shown(&lookup("gui-mod-requires"));
    let gap =
        requires.absolute_position().y - (notice.absolute_position().y + notice.size().height);
    assert!(gap < 40.0, "the relations sit {gap}px under the notice");
}

#[test]
fn a_dependent_that_is_turned_off_says_so() {
    let ui = window();
    managing_a_mod(&ui);
    assert!(
        visible(&ui, &lookup("gui-mod-relation-disabled")),
        "a mod that is off is not stopped by this one, and the list must not imply it is"
    );
}

/// The regression this list exists to prevent: a mod declares project ids its
/// catalog does not answer for, and wearing "not installed here" they read as
/// mods the user merely has to go and fetch.
#[test]
fn a_declaration_the_catalog_cannot_resolve_is_not_offered_as_something_to_install() {
    let ui = window();
    managing_a_mod(&ui);
    ui.set_mod_action_requires(rows(&[
        row(
            "200200",
            "gui-mod-relation-required",
            "gui-mod-relation-unknown-project",
        ),
        row(
            "200300",
            "gui-mod-relation-required",
            "gui-mod-relation-no-release",
        ),
    ]));

    assert!(visible(&ui, &lookup("gui-mod-relation-unknown-project")));
    assert!(visible(&ui, &lookup("gui-mod-relation-no-release")));
    assert!(
        !visible(&ui, &lookup("gui-mod-relation-absent")),
        "neither declaration is a mod that installing would supply"
    );
}

#[test]
fn a_resolved_declaration_is_named_without_its_id() {
    let ui = window();
    managing_a_mod(&ui);
    ui.set_mod_action_requires(rows(&[named_row(
        "Absent Library",
        "200200",
        "gui-mod-relation-no-release",
    )]));

    assert!(
        visible(&ui, "Absent Library"),
        "a reader scans this list by name, not by id"
    );
    assert!(
        !visible(&ui, "200200"),
        "an id tells the reader nothing the name does not"
    );
}

#[test]
fn every_relation_shows_whether_its_mod_is_here_turned_off_or_not_installed() {
    let ui = window();
    managing_a_mod(&ui);
    ui.set_mod_action_requires(rows(&[
        row("LibX", "gui-mod-relation-required", ""),
        row(
            "Sky GUIs",
            "gui-mod-relation-required",
            "gui-mod-relation-disabled",
        ),
        row(
            "Botania",
            "gui-mod-relation-required",
            "gui-mod-relation-absent",
        ),
    ]));
    ui.set_mod_action_required_by(rows(&[]));
    settle(&ui);

    for (name, presence) in [
        ("LibX", "gui-mod-relation-installed"),
        ("Sky GUIs", "gui-mod-relation-disabled"),
        ("Botania", "gui-mod-relation-absent"),
    ] {
        let name = bounds(&ui, name).expect("the relation is named");
        let middle = f32::midpoint(name.1, name.3);
        assert!(
            ElementHandle::find_by_accessible_label(&ui, &lookup(presence)).any(|element| {
                let top = element.absolute_position().y;
                element.accessible_role() == Some(AccessibleRole::Image)
                    && element.absolute_position().x < name.0
                    && top <= middle
                    && middle <= top + element.size().height
            }),
            "no symbol for {presence} in front of the name"
        );
    }
}

#[test]
fn pressing_a_relation_opens_the_project_it_names() {
    let ui = window();
    let opened: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let recorded = Rc::clone(&opened);
    ui.on_open_related_project(move |provider, id| {
        recorded
            .borrow_mut()
            .push((provider.to_string(), id.to_string()));
    });
    managing_a_mod(&ui);
    ui.set_mod_action_requires(rows(&[
        named_row("Absent Library", "200200", "gui-mod-relation-no-release"),
        row("LibX", "gui-mod-relation-required", ""),
    ]));
    settle(&ui);

    for name in ["LibX", "Absent Library"] {
        let (left, top, right, bottom) = bounds(&ui, name).expect("the relation is named");
        let position = LogicalPosition::new(f32::midpoint(left, right), f32::midpoint(top, bottom));
        for event in [
            WindowEvent::PointerMoved { position },
            WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            },
            WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            },
        ] {
            ui.window().dispatch_event(event);
        }
    }
    assert_eq!(
        opened.borrow().as_slice(),
        [("modrinth".to_owned(), "200200".to_owned())],
        "a relation with a project opens it, and one without opens nothing"
    );
}

#[test]
fn an_unasked_mod_offers_the_refresh_rather_than_claiming_it_needs_nothing() {
    let ui = window();
    managing_a_mod(&ui);
    ui.set_mod_action_requires(rows(&[]));
    ui.set_mod_action_requires_note(lookup("gui-mod-requires-unrecorded").into());
    ui.set_mod_action_relations_refreshable(true);

    assert!(visible(&ui, &lookup("gui-mod-requires-unrecorded")));
    assert!(
        visible(&ui, &lookup("gui-mod-impact-refresh")),
        "the note has to carry the action that answers it"
    );

    // The same list, for a mod whose catalog did answer.
    ui.set_mod_action_requires_note(lookup("gui-mod-requires-nothing").into());
    ui.set_mod_action_relations_refreshable(false);
    assert!(
        !visible(&ui, &lookup("gui-mod-impact-refresh")),
        "there is nothing to refresh once the catalog has answered"
    );
}

/// Relations a catalog has named, none of them installable here.
fn many(prefix: &str, count: usize) -> Vec<RelationRow> {
    (0..count)
        .map(|index| {
            named_row(
                &format!("{prefix} {index}"),
                &format!("{prefix}-id-{index}"),
                "gui-mod-relation-no-release",
            )
        })
        .collect()
}

fn releases(count: usize) -> ModelRc<ModVersionRow> {
    ModelRc::new(VecModel::from(
        (0..count)
            .map(|index| ModVersionRow {
                version_id: format!("v{index}").into(),
                name: format!("Release {index}").into(),
                number: format!("Release {index}").into(),
                channel: "release".into(),
                published: "2026-09-01".into(),
                ..ModVersionRow::default()
            })
            .collect::<Vec<_>>(),
    ))
}

fn settle(ui: &AppWindow) {
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render");
}

/// The drawn element with this label, as its left, top, right, and bottom.
fn bounds(ui: &AppWindow, label: &str) -> Option<(f32, f32, f32, f32)> {
    ElementHandle::find_by_accessible_label(ui, label)
        .find(|element| element.size().width > 0.0 && element.size().height > 0.0)
        .map(|element| {
            let (at, size) = (element.absolute_position(), element.size());
            (at.x, at.y, at.x + size.width, at.y + size.height)
        })
}

/// How many of the rows `{prefix} 0..` are drawn whole above `limit`.
fn rows_above(ui: &AppWindow, prefix: &str, limit: f32) -> usize {
    (0..40)
        .filter_map(|index| bounds(ui, &format!("{prefix} {index}")))
        .filter(|(_, _, _, bottom)| *bottom <= limit)
        .count()
}

#[test]
fn a_mod_with_several_dependencies_shows_them_without_scrolling() {
    let ui = window();
    for scale in [1.0_f32, 1.25] {
        ui.global::<Theme>().set_text_scale(scale);
        managing_a_mod(&ui);
        ui.set_mod_versions(releases(20));
        ui.set_mod_action_requires(rows(&many("Library", 7)));
        ui.set_mod_action_required_by(rows(&[]));
        settle(&ui);

        let below = bounds(&ui, &lookup("gui-mod-required-by"))
            .expect("the other direction is named")
            .1;
        assert_eq!(
            rows_above(&ui, "Library", below),
            7,
            "every dependency is in view at text scale {scale}"
        );
    }
}

#[test]
fn the_release_list_gets_the_room_a_short_relation_list_leaves() {
    let ui = window();
    managing_a_mod(&ui);
    ui.set_mod_versions(releases(20));
    let heading_top = |count: usize| {
        ui.set_mod_action_requires(rows(&many("Library", count)));
        ui.set_mod_action_required_by(rows(&many("Dependent", 1)));
        settle(&ui);
        bounds(&ui, &lookup("gui-mod-requires"))
            .expect("the direction is named")
            .1
    };
    let (one, six) = (heading_top(1), heading_top(6));
    assert!(
        one > six + 100.0,
        "one relation starts at {one}px and six at {six}px"
    );
}

#[test]
fn a_direction_with_nothing_to_list_leaves_the_other_one_the_whole_width() {
    let ui = window();
    managing_a_mod(&ui);
    ui.set_mod_versions(releases(3));
    ui.set_mod_action_requires(rows(&many("Library", 3)));
    settle(&ui);
    let kind = lookup("gui-mod-relation-required");
    let beside = bounds(&ui, &kind)
        .expect("the row says what the relation is")
        .2;

    ui.set_mod_action_required_by(rows(&[]));
    settle(&ui);
    let alone = bounds(&ui, &kind)
        .expect("the row says what the relation is")
        .2;
    assert!(
        alone > beside + 300.0,
        "the rows end at {alone}px alone and at {beside}px beside another list"
    );
    assert!(visible(&ui, &lookup("gui-mod-required-by-nothing")));
}

/// Two long lists in the smallest window still leave a few releases to choose
/// from and every action inside the dialog.
#[test]
fn long_relation_lists_leave_the_releases_and_the_actions_in_view() {
    const WIDTH: u16 = 1000;
    const HEIGHT: u16 = 760;
    // The dialog keeps this far from the window's edge, and its content this
    // far from its own.
    const MARGIN: f32 = 40.0 + 22.0;
    let ui = window();
    ui.window()
        .set_size(PhysicalSize::new(u32::from(WIDTH), u32::from(HEIGHT)));
    for scale in [1.0_f32, 1.25] {
        ui.global::<Theme>().set_text_scale(scale);
        managing_a_mod(&ui);
        ui.set_mod_versions(releases(20));
        ui.set_mod_action_requires(rows(&many("Library", 40)));
        ui.set_mod_action_required_by(rows(&many("Dependent", 40)));
        ui.set_mod_action_relations_refreshable(true);
        ui.set_mod_action_can_change(true);
        ui.set_mod_action_can_update(true);
        ui.set_mod_action_can_remove(true);
        ui.set_mod_action_is_pack_owned(true);
        ui.set_mod_action_pack_original_version("v3".into());
        settle(&ui);

        let action = bounds(&ui, &lookup("gui-mod-change-version")).expect("the action is offered");
        assert!(
            action.3 <= f32::from(HEIGHT) - MARGIN + 0.5,
            "the actions end at {}px at text scale {scale}",
            action.3
        );
        let relations = bounds(&ui, &lookup("gui-mod-requires"))
            .expect("the direction is named")
            .1;
        assert!(
            rows_above(&ui, "Release", relations) >= 2,
            "too few releases are in view at text scale {scale}"
        );
        assert!(
            rows_above(&ui, "Library", action.1) >= 2,
            "too few relations are in view at text scale {scale}"
        );
    }
}

/// The most the dialog can say at once: a mod nothing has asked about, needed
/// by many others, whose last action failed for a reason several lines long.
#[test]
fn every_line_of_text_at_once_leaves_the_actions_inside_the_smallest_window() {
    const HEIGHT: u16 = 760;
    // The dialog keeps this far from the window's edge, and its content this
    // far from its own.
    const MARGIN: f32 = 40.0 + 22.0;
    let ui = window();
    ui.window()
        .set_size(PhysicalSize::new(1000, u32::from(HEIGHT)));
    for scale in [1.0_f32, 1.25] {
        ui.global::<Theme>().set_text_scale(scale);
        managing_a_mod(&ui);
        ui.set_mod_versions(releases(20));
        ui.set_mod_action_requires(rows(&[]));
        ui.set_mod_action_requires_note(lookup("gui-mod-requires-unrecorded").into());
        ui.set_mod_action_required_by(rows(&many("Dependent", 40)));
        ui.set_mod_action_relations_refreshable(true);
        ui.set_mod_action_can_change(true);
        ui.set_mod_action_can_update(true);
        ui.set_mod_action_notice("Another mod needs this one.".into());
        ui.set_modal_error("First line.\nSecond line.\nThird line.".into());
        settle(&ui);

        let action = bounds(&ui, &lookup("gui-mod-change-version")).expect("the action is offered");
        assert!(
            action.3 <= f32::from(HEIGHT) - MARGIN + 0.5,
            "the actions end at {}px at text scale {scale}",
            action.3
        );
        assert!(
            bounds(&ui, "Release 0").is_some() && bounds(&ui, "Dependent 0").is_some(),
            "both lists stay in view at text scale {scale}"
        );
    }
}

#[test]
fn a_relation_list_too_long_for_the_dialog_scrolls_to_its_last_row() {
    let ui = window();
    managing_a_mod(&ui);
    ui.set_mod_versions(releases(20));
    ui.set_mod_action_requires(rows(&many("Library", 40)));
    settle(&ui);
    assert!(bounds(&ui, "Library 39").is_none(), "forty rows do not fit");

    let (left, top, ..) = bounds(&ui, "Library 1").expect("the list starts at its first row");
    let position = LogicalPosition::new(left + 4.0, top + 4.0);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.0,
        delta_y: -5000.0,
    });
    settle(&ui);
    assert!(
        bounds(&ui, "Library 39").is_some(),
        "the last relation cannot be reached"
    );
}

#[test]
fn a_shortened_relation_name_says_the_whole_name_on_hover() {
    let ui = window();
    managing_a_mod(&ui);
    let name = "An Unreasonably Long Library Name That No Column Beside Another One Has Room For";
    ui.set_mod_action_requires(rows(&[named_row(
        name,
        "200200",
        "gui-mod-relation-unknown-project",
    )]));
    settle(&ui);

    let shown = || {
        ElementHandle::find_by_accessible_label(&ui, name)
            .filter(|element| element.size().width > 0.0)
            .count()
    };
    assert_eq!(shown(), 1);
    let (left, top, ..) = bounds(&ui, name).expect("the relation is named");
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(left + 4.0, top + 4.0),
    });
    mock_elapsed_time(Duration::from_millis(600));
    settle(&ui);
    assert_eq!(shown(), 2, "the cut name has no note with the whole of it");
}

#[test]
fn hovering_the_symbol_of_a_relation_says_why_its_mod_is_not_here() {
    let ui = window();
    managing_a_mod(&ui);
    ui.set_mod_action_requires(rows(&many("Library", 1)));
    settle(&ui);

    let state = lookup("gui-mod-relation-no-release");
    let written = || {
        ElementHandle::find_by_accessible_label(&ui, &state)
            .filter(|element| {
                element.size().width > 0.0
                    && element.accessible_role() != Some(AccessibleRole::Image)
            })
            .count()
    };
    assert_eq!(written(), 0, "the row leaves the state to its symbol");
    let (left, top, right, bottom) = bounds(&ui, &state).expect("the row has a symbol");
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(f32::midpoint(left, right), f32::midpoint(top, bottom)),
    });
    mock_elapsed_time(Duration::from_millis(600));
    settle(&ui);
    assert_eq!(written(), 1, "the symbol does not explain itself");
}

#[test]
fn a_note_of_several_lines_stays_clear_of_what_follows_it() {
    let ui = window();
    managing_a_mod(&ui);
    let note = lookup("gui-mod-requires-unanswerable").repeat(4);
    ui.set_mod_action_requires(rows(&[]));
    ui.set_mod_action_requires_note(note.clone().into());
    settle(&ui);

    let note = bounds(&ui, &note).expect("the note is shown");
    let next = bounds(&ui, &lookup("gui-mod-required-by")).expect("the direction is named");
    assert!(note.3 - note.1 > 30.0, "the note has to wrap here");
    assert!(
        note.3 <= next.1,
        "the note ends at {}px and the next heading starts at {}px",
        note.3,
        next.1
    );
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
        lookup_args(id.as_str(), [("count", Arg::from(i64::from(count)))]).into()
    });
    global.on_value(|id, value| {
        lookup_args(id.as_str(), [("value", Arg::from(value.as_str()))]).into()
    });
    global.on_values(|id, first, second| {
        lookup_args(
            id.as_str(),
            [
                ("first", Arg::from(first.as_str())),
                ("second", Arg::from(second.as_str())),
            ],
        )
        .into()
    });
}
