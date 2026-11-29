//! Deleting every turned-off mod of a host from the Mods tab.
//!
//! The action is offered only while something is turned off, says why it is
//! unavailable during an isolation session, and confirms through a dialog that
//! lists the jars before anything is deleted.

#![allow(clippy::panic)]

use crate::support;

use std::cell::RefCell;
use std::rc::Rc;

use ephervex_gui::ui::{AppWindow, GuiI18n, ImpactRow, InstanceRow};
use ephervex_i18n::{Arg, lookup, lookup_args};
use i_slint_backend_testing::{ElementHandle, TestingBackend, TestingBackendOptions};
use slint::{ComponentHandle, ModelRc, PhysicalSize, VecModel};

#[test]
fn the_action_is_absent_while_nothing_is_turned_off() {
    let ui = window();
    show(&ui, 0, false);

    assert!(button(&ui).is_none());
}

#[test]
fn the_action_asks_for_the_preview_of_the_host_it_is_pressed_on() {
    let ui = window();
    let asked: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let record = Rc::clone(&asked);
    ui.on_plan_delete_disabled_mods(move |kind, id| {
        record.borrow_mut().push((kind.to_string(), id.to_string()));
    });
    show(&ui, 3, false);

    let action = button(&ui).expect("something is turned off");
    assert_eq!(action.accessible_enabled(), Some(true));
    action.invoke_accessible_default_action();

    assert_eq!(
        asked.borrow().as_slice(),
        [("client".to_owned(), "an-id".to_owned())]
    );
}

#[test]
fn the_action_is_unavailable_and_says_why_during_an_isolation_session() {
    let ui = window();
    show(&ui, 3, true);

    let action = button(&ui).expect("something is turned off");
    assert_eq!(action.accessible_enabled(), Some(false));
    assert_eq!(
        action.accessible_description().as_deref(),
        Some(lookup("gui-hint-delete-disabled-mods-isolation").as_str())
    );
}

#[test]
fn the_dialog_lists_the_jars_and_deletes_only_after_confirmation() {
    let ui = window();
    let confirmed: Rc<RefCell<u32>> = Rc::default();
    let count = Rc::clone(&confirmed);
    ui.on_confirm_delete_disabled_mods(move || *count.borrow_mut() += 1);
    ui.set_delete_disabled_kind("client".into());
    ui.set_delete_disabled_host("an-id".into());
    ui.set_delete_disabled_rows(rows(&["Alpha", "Beta"]));
    ui.set_delete_disabled_needed_by(rows(&["Gamma"]));
    ui.set_modal("delete-disabled-mods".into());
    settle(&ui);

    assert!(visible(&ui, &lookup("gui-modal-delete-disabled-mods")));
    assert!(visible(
        &ui,
        &lookup_args(
            "gui-delete-disabled-mods-detail",
            [("count", Arg::from(2_i64))]
        )
    ));
    assert!(visible(
        &ui,
        &lookup_args(
            "gui-delete-disabled-mods-needed-by",
            [("count", Arg::from(1_i64))]
        )
    ));
    assert_eq!(*confirmed.borrow(), 0, "nothing is deleted by opening it");

    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-delete"))
        .find(|element| element.size().width > 0.0)
        .expect("the dialog offers the deletion")
        .invoke_accessible_default_action();

    assert_eq!(*confirmed.borrow(), 1);
}

fn rows(names: &[&str]) -> ModelRc<ImpactRow> {
    ModelRc::from(Rc::new(VecModel::from(
        names
            .iter()
            .map(|name| ImpactRow {
                name: (*name).into(),
                logical_path: format!("mods/{name}.jar").into(),
                distance: 1,
            })
            .collect::<Vec<_>>(),
    )))
}

fn button(ui: &AppWindow) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, &lookup("gui-delete-disabled-mods"))
        .find(|element| element.size().width > 0.0)
}

fn visible(ui: &AppWindow, label: &str) -> bool {
    ElementHandle::find_by_accessible_label(ui, label).any(|element| element.size().width > 0.0)
}

fn settle(ui: &AppWindow) {
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render");
}

fn show(ui: &AppWindow, disabled_mods: i32, isolation_active: bool) {
    let mut view = support::client_view(InstanceRow {
        id: "an-id".into(),
        ..InstanceRow::default()
    });
    view.disabled_mods = disabled_mods;
    view.isolation_active = isolation_active;
    support::show(ui, vec![view], vec![support::pane(1, 0, "Mods")]);
    settle(ui);
}

fn window() -> AppWindow {
    slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
        renderer_name: Some("software".into()),
        mock_time: true,
        threading: false,
    })))
    .expect("testing backend");
    let ui = AppWindow::new().expect("window");
    let global = ui.global::<GuiI18n>();
    global.on_text(|id| lookup(id.as_str()).into());
    global.on_count(|id, count| {
        lookup_args(id.as_str(), [("count", Arg::from(i64::from(count)))]).into()
    });
    global.on_value(|id, value| {
        lookup_args(id.as_str(), [("value", Arg::from(value.as_str()))]).into()
    });
    ui.window().set_size(PhysicalSize::new(1480, 900));
    ui.show().expect("show");
    ui
}
