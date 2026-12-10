//! The import dialog's storage choice, which is its own and not the New
//! Instance dialog's.

use crate::support;

use std::cell::RefCell;
use std::rc::Rc;

use ephervex_gui::ui::AppWindow;
use ephervex_i18n::lookup;
use i_slint_backend_testing::ElementHandle;
use slint::{ComponentHandle, ModelRc, VecModel};

fn import_dialog() -> AppWindow {
    let ui = support::test_window();
    // Over the settings with one instance listed, so the only "Import Modpack"
    // button is the dialog's own.
    support::open_settings(&ui, "General");
    ui.set_instances(ModelRc::new(VecModel::from(vec![
        ephervex_gui::ui::InstanceRow {
            id: "listed".into(),
            name: "Listed".into(),
            ..ephervex_gui::ui::InstanceRow::default()
        },
    ])));
    ui.set_import_ready(true);
    ui.set_modal("import".into());
    settle(&ui);
    ui
}

fn settle(ui: &AppWindow) {
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render");
}

/// The dialog's own button: the widest enabled control with the label, since
/// the page behind the dialog has an "Import Modpack" button too.
fn button(ui: &AppWindow, label: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|element| element.accessible_enabled().is_some())
        .max_by(|left, right| left.size().width.total_cmp(&right.size().width))
        .filter(|element| element.size().width > 0.0)
}

fn record_imports(ui: &AppWindow) -> Rc<RefCell<Vec<bool>>> {
    let calls: Rc<RefCell<Vec<bool>>> = Rc::default();
    let sink = Rc::clone(&calls);
    ui.on_submit_import(move |_name, persistent, _server, _pack| {
        sink.borrow_mut().push(persistent);
    });
    calls
}

#[test]
fn an_import_ignores_the_storage_chosen_in_the_new_instance_dialog() {
    let ui = import_dialog();
    let calls = record_imports(&ui);
    ui.set_create_persistent(true);
    settle(&ui);

    button(&ui, &lookup("gui-import-modpack"))
        .expect("the import button")
        .invoke_accessible_default_action();

    assert_eq!(calls.borrow().as_slice(), [false]);
}

#[test]
fn the_import_storage_toggle_does_not_change_the_new_instance_dialog() {
    let ui = import_dialog();
    let calls = record_imports(&ui);
    ui.set_import_persistent(true);
    settle(&ui);

    button(&ui, &lookup("gui-import-modpack"))
        .expect("the import button")
        .invoke_accessible_default_action();

    assert_eq!(calls.borrow().as_slice(), [true]);
    assert!(!ui.get_create_persistent());
}
