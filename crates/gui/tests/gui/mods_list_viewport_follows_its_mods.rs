//! A mods list that is re-sorted, filtered, or answered while the user is
//! looking at it keeps showing the same mods, and a switch that was pressed
//! says it is waiting.
//!
//! The viewport is a pixel offset. Rows that arrive above it, or a lookup that
//! gives jars their real names and so a different order, would otherwise leave
//! the same pixels showing other mods and the one the user just acted on
//! somewhere else.

#![allow(clippy::panic)]

use std::cell::Cell;
use std::rc::Rc;

use ephervex_gui::ui::{AppWindow, ModRow};
use i_slint_backend_testing::ElementHandle;
use slint::platform::{Key, PointerEventButton};
use slint::{Model, VecModel};

use crate::mods_list_keyboard_focus::{
    Geometry, focused, geometry, list, loads, mod_row, press, scroll_list, settle, show, tab_to,
    title,
};
use crate::support;

/// How many pixels of tolerance a row's place may differ by after rows move.
const PLACE_TOLERANCE: f32 = 1.5;

fn named(prefix: &str, count: usize) -> Vec<ModRow> {
    (0..count)
        .map(|index| mod_row(&format!("{prefix} {index:03}")))
        .collect()
}

/// `later` written into the list the way the controller writes a new list into
/// the one on screen: row by row, with the order counter moved when the mods or
/// their order changed.
fn replace(ui: &AppWindow, model: &Rc<VecModel<ModRow>>, later: Vec<ModRow>) {
    while model.row_count() > later.len() {
        model.remove(model.row_count() - 1);
    }
    for (index, row) in later.into_iter().enumerate() {
        if index < model.row_count() {
            if model.row_data(index).as_ref() != Some(&row) {
                model.set_row_data(index, row);
            }
        } else {
            model.push(row);
        }
    }
    support::update_host(ui, 0, |view| view.mods_order += 1);
    settle(ui);
}

fn switch(ui: &AppWindow, title: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, &loads(title)).next()
}

/// Where the list sits on screen, read once while its first rows are shown: it
/// is found by a mod's switch, and a later list may not have that mod.
fn bounds(ui: &AppWindow) -> Geometry {
    geometry(&list(ui))
}

/// Where a mod's switch sits, top edge, when the list shows it whole.
fn place(ui: &AppWindow, list: Geometry, title: &str) -> Option<f32> {
    let (_, list_top, _, list_height) = list;
    let (_, y, _, height) = geometry(&switch(ui, title)?);
    (y >= list_top && y + height <= list_top + list_height).then_some(y)
}

/// The first mod of `titles` the list shows whole, from the top.
fn first_in_view(ui: &AppWindow, list: Geometry, titles: &[String]) -> (String, f32) {
    titles
        .iter()
        .filter_map(|title| place(ui, list, title).map(|y| (title.clone(), y)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("the list shows a mod")
}

fn titles(rows: &[ModRow]) -> Vec<String> {
    rows.iter().map(|row| row.title.to_string()).collect()
}

#[test]
fn a_scrolled_list_keeps_its_first_visible_mod_in_place_when_other_mods_sort_above_it() {
    let original = named("Mod", 80);
    let (ui, model) = show(&original);
    let list = bounds(&ui);
    scroll_list(&ui, -700.0);
    let (anchor, before) = first_in_view(&ui, list, &titles(&original));
    assert_ne!(anchor, title(0), "the list did scroll");

    // A lookup names jars that sort ahead of everything on screen.
    let mut later = named("Aaa", 25);
    later.extend(original.clone());
    replace(&ui, &model, later.clone());

    let after = place(&ui, list, &anchor).unwrap_or_else(|| panic!("{anchor} left the view"));
    assert!(
        (after - before).abs() <= PLACE_TOLERANCE,
        "{anchor} moved from {before} to {after}"
    );
}

#[test]
fn a_scrolled_list_keeps_its_place_when_the_rows_are_re_sorted() {
    let original = named("Mod", 80);
    let (ui, model) = show(&original);
    let list = bounds(&ui);
    scroll_list(&ui, -700.0);
    let (anchor, before) = first_in_view(&ui, list, &titles(&original));

    let mut later = original.clone();
    later.reverse();
    later.rotate_left(7);
    replace(&ui, &model, later);

    let after = place(&ui, list, &anchor).unwrap_or_else(|| panic!("{anchor} left the view"));
    assert!((after - before).abs() <= PLACE_TOLERANCE);
}

#[test]
fn a_list_that_was_not_scrolled_stays_at_its_top() {
    let original = named("Mod", 80);
    let (ui, model) = show(&original);
    let list = bounds(&ui);
    let (_, top) = first_in_view(&ui, list, &titles(&original));

    let mut later = named("Aaa", 25);
    later.extend(original);
    replace(&ui, &model, later);

    let after = place(&ui, list, &title_of(&named("Aaa", 1))).expect("the new first mod is on top");
    assert!(
        (after - top).abs() <= PLACE_TOLERANCE,
        "the list opened where it was scrolled to instead of staying at its top"
    );
}

fn title_of(rows: &[ModRow]) -> String {
    rows[0].title.to_string()
}

#[test]
fn the_mod_just_acted_on_stays_where_it_was_clicked() {
    let original = named("Mod", 80);
    let (ui, model) = show(&original);
    let list = bounds(&ui);
    scroll_list(&ui, -700.0);
    let shown = titles(&original);
    // Not the first one in view: the one the pointer is over.
    let clicked = shown
        .iter()
        .filter(|title| place(&ui, list, title).is_some())
        .nth(4)
        .expect("a mod in the middle of the view")
        .clone();
    let before = place(&ui, list, &clicked).expect("in view");
    switch(&ui, &clicked)
        .expect("built")
        .mock_single_click(PointerEventButton::Left);

    let mut later = named("Aaa", 12);
    later.extend(original);
    replace(&ui, &model, later);

    let after = place(&ui, list, &clicked).unwrap_or_else(|| panic!("{clicked} left the view"));
    assert!(
        (after - before).abs() <= PLACE_TOLERANCE,
        "{clicked} moved from {before} to {after}"
    );
}

#[test]
fn keyboard_focus_follows_a_mod_to_its_new_row() {
    let original = named("Mod", 40);
    let (ui, model) = show(&original);
    let list = bounds(&ui);
    tab_to(&ui, &loads(&title(3)));
    assert_eq!(focused(&ui), Some(loads(&title(3))));

    let mut later = named("Aaa", 5);
    later.extend(original);
    replace(&ui, &model, later);
    settle(&ui);

    assert_eq!(
        focused(&ui),
        Some(loads(&title(3))),
        "the focus stayed on the row position instead of following the mod"
    );
    assert!(
        place(&ui, list, &title(3)).is_some(),
        "the focused mod was left out of view"
    );
}

#[test]
fn keyboard_focus_is_not_pulled_back_after_the_user_moved_it_away() {
    let original = named("Mod", 40);
    let (ui, model) = show(&original);
    tab_to(&ui, &loads(&title(3)));
    press(&ui, Key::Tab);
    press(&ui, Key::Tab);
    assert_eq!(focused(&ui), Some(loads(&title(4))));

    let mut later = named("Aaa", 5);
    later.extend(original);
    replace(&ui, &model, later);

    assert_eq!(focused(&ui), Some(loads(&title(4))));
}

#[test]
fn a_pending_switch_ignores_presses_and_says_it_is_waiting() {
    let mut rows = named("Mod", 3);
    rows[1].pending = true;
    let (ui, _model) = show(&rows);
    let asked = Rc::new(Cell::new(0));
    let counted = Rc::clone(&asked);
    ui.on_set_mod_enabled(move |_, _, _, _, _| counted.set(counted.get() + 1));

    let waiting = switch(&ui, &title(1)).expect("built");
    assert_eq!(waiting.accessible_enabled(), Some(false));
    assert_eq!(
        waiting.accessible_checked(),
        Some(true),
        "the switch still reports what the list says"
    );
    waiting.mock_single_click(PointerEventButton::Left);
    assert_eq!(asked.get(), 0, "a press while waiting was sent");

    let ready = switch(&ui, &title(0)).expect("built");
    assert_eq!(ready.accessible_enabled(), Some(true));
    ready.mock_single_click(PointerEventButton::Left);
    assert_eq!(asked.get(), 1);
}
