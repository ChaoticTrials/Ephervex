//! What the log views offer, and where each control leads.
//!
//! All three findings here are markup: a control that only exists while there
//! is somewhere to scroll to, chips that decide which of three readings of a
//! log is shown, and a Start that has to leave the user looking at the output.
//! None of it is visible from the callbacks alone, so the window is built and
//! clicked for real.

use crate::support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ephervex_gui::ui::{
    AppWindow, DiagnosticRow, GuiI18n, InstanceRow, LogChunk, LogView, ServerRow, Theme,
};
use ephervex_i18n::{Arg, lookup, lookup_args};
use i_slint_backend_testing::{
    AccessibleRole, ElementHandle, TestingBackend, TestingBackendOptions,
};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, ModelTracker, PhysicalSize, SharedString,
    VecModel,
};

#[test]
fn a_log_scrolled_up_offers_a_way_back_to_the_bottom() {
    let ui = window();
    let followed: Rc<RefCell<Vec<bool>>> = Rc::default();
    let record = Rc::clone(&followed);
    ui.on_log_follow(move |pane, follow| {
        assert_eq!(pane, 1, "the pane whose viewer it is");
        record.borrow_mut().push(follow);
    });

    server_logs(&ui);
    // Far more lines than fit, so the view has somewhere to go, and following
    // off, which is the state someone who scrolled up is in.
    set_view(&ui, |view| {
        view.chunks = chunks(400);
        view.has_content = true;
        view.follow = false;
    });
    settle(&ui);
    scroll_up_by_wheel(&ui, false);

    let jump = ElementHandle::find_by_accessible_label(&ui, &lookup("gui-jump-latest"))
        .find(|element| element.size().width > 0.0)
        .expect("a log with more lines than fit offers a way to its end");
    jump.mock_single_click(PointerEventButton::Left);
    settle(&ui);

    assert_eq!(
        followed.borrow().as_slice(),
        [true],
        "arriving at the end must resume following, or the next line scrolls away again"
    );
}

#[test]
fn a_log_that_fits_offers_nothing_to_scroll_to() {
    let ui = window();
    server_logs(&ui);
    set_view(&ui, |view| {
        view.chunks = chunks(2);
        view.has_content = true;
    });
    settle(&ui);

    assert!(
        ElementHandle::find_by_accessible_label(&ui, &lookup("gui-jump-latest"))
            .all(|element| element.size().width == 0.0),
        "a view already showing everything must not offer a button that does nothing"
    );
}

#[test]
fn resuming_following_takes_a_log_scrolled_up_to_its_end() {
    let ui = window();
    server_logs(&ui);
    set_view(&ui, |view| {
        view.chunks = chunks(400);
        view.has_content = true;
        view.follow = false;
    });
    settle(&ui);
    scroll_up_by_wheel(&ui, false);
    assert!(
        !shows_line(&ui, "line 399"),
        "the log starts away from its end"
    );

    // The rows were drawn as they arrived, so resuming changes no row and the
    // view has to be taken to the end by the switch itself. The row is updated
    // in place, as the controller does, which keeps the viewer's list alive.
    let views = ui.get_log_views();
    let mut view = views.row_data(0).expect("the viewer's row");
    view.follow = true;
    views.set_row_data(0, view);
    settle(&ui);

    assert!(
        shows_line(&ui, "line 399"),
        "a view that follows again is at the newest output"
    );
}

#[test]
fn a_log_scrolled_up_keeps_its_place_while_old_rows_leave_the_front() {
    let ui = window();
    server_logs(&ui);
    let rows: Rc<VecModel<LogChunk>> = Rc::new(VecModel::from(
        (0..400)
            .map(|index| LogChunk {
                text: format!("[12:00:00] [Server thread/INFO]: line {index}").into(),
                level: "info".into(),
            })
            .collect::<Vec<_>>(),
    ));
    let shared = Rc::clone(&rows);
    set_view(&ui, move |view| {
        view.chunks = ModelRc::from(shared);
        view.has_content = true;
        view.follow = false;
    });
    settle(&ui);
    scroll_up_by_wheel(&ui, false);
    let position_of = |ui: &AppWindow, text: &str| {
        console_rows(ui)
            .iter()
            .find(|row| {
                row.accessible_value()
                    .is_some_and(|value| value.ends_with(text))
            })
            .map(|row| row.absolute_position().y)
    };
    let watched = format!("line {}", line_of(&console_rows(&ui)[3]));
    let before = position_of(&ui, &watched).expect("the watched line is on screen");

    // The oldest output is deleted as new output arrives.
    rows.remove(0);
    rows.remove(0);
    rows.push(LogChunk {
        text: "[12:00:01] [Server thread/INFO]: newest".into(),
        level: "info".into(),
    });
    update_view(&ui, |view| {
        view.dropped_rows += 2;
        view.revision += 1;
    });
    settle(&ui);

    assert_eq!(
        position_of(&ui, &watched),
        Some(before),
        "the text being read stays where it was"
    );
}

#[test]
fn the_new_lines_indicator_resumes_following_when_pressed() {
    let ui = window();
    let followed: Rc<RefCell<Vec<bool>>> = Rc::default();
    let record = Rc::clone(&followed);
    ui.on_log_follow(move |_, follow| record.borrow_mut().push(follow));

    server_logs(&ui);
    set_view(&ui, |view| {
        view.chunks = chunks(400);
        view.has_content = true;
        view.follow = false;
        view.pending_lines = 3;
    });
    settle(&ui);

    let indicator = ElementHandle::find_by_accessible_label(
        &ui,
        &lookup_args("gui-new-log-lines", [("count", Arg::Count(3))]),
    )
    .find(|element| element.size().width > 0.0)
    .expect("output that arrived below the view is announced");
    indicator.mock_single_click(PointerEventButton::Left);
    settle(&ui);

    assert_eq!(followed.borrow().as_slice(), [true]);
}

/// A log that is still being written to, shared with the view as the
/// controller shares it: the rows are appended in place and the row's
/// revision is bumped, which is what a viewer reacts to.
struct GrowingLog {
    rows: Rc<VecModel<LogChunk>>,
    /// The number the next line is given, which keeps counting when the
    /// oldest rows leave.
    next: Cell<usize>,
}

impl GrowingLog {
    fn show(ui: &AppWindow, count: usize, wrap: bool, follow: bool) -> Self {
        let rows: Rc<VecModel<LogChunk>> = Rc::new(VecModel::from(
            (0..count)
                .map(|index| numbered_chunk(index, wrap))
                .collect::<Vec<_>>(),
        ));
        server_logs(ui);
        let shared = Rc::clone(&rows);
        set_view(ui, move |view| {
            view.chunks = ModelRc::from(shared);
            view.has_content = true;
            view.wrap_lines = wrap;
            view.follow = follow;
        });
        // The controller answers a follow request by writing the row back with
        // following changed, in place, which keeps the viewer's list alive.
        let weak = ui.as_weak();
        ui.on_log_follow(move |_, follow| {
            let ui = weak.upgrade().expect("the window");
            let views = ui.get_log_views();
            let mut view = views.row_data(0).expect("the viewer's row");
            view.follow = follow;
            views.set_row_data(0, view);
        });
        settle(ui);
        // The first rows are announced like every later change.
        Self::announce(ui, 0);
        if !follow {
            scroll_up_by_wheel(ui, false);
        }
        Self {
            rows,
            next: Cell::new(count),
        }
    }

    /// Appends one line the way a poll of the log does: rows first, then the
    /// view's row, with its revision moved on.
    fn append(&self, ui: &AppWindow, wrap: bool) {
        self.rows.push(self.take_next(wrap));
        Self::announce(ui, 0);
    }

    fn take_next(&self, wrap: bool) -> LogChunk {
        let index = self.next.get();
        self.next.set(index + 1);
        numbered_chunk(index, wrap)
    }

    /// A line that arrives as the oldest one is deleted, so the row count does
    /// not change.
    fn roll(&self, ui: &AppWindow, wrap: bool) {
        self.rows.remove(0);
        self.rows.push(self.take_next(wrap));
        Self::announce(ui, 1);
    }

    /// Like `roll`, but the clock moves on by `wait` and the view is drawn once,
    /// so what is on screen is what a frame shows that soon after the line.
    fn roll_within(&self, ui: &AppWindow, wrap: bool, wait: u64) {
        self.rows.remove(0);
        self.rows.push(self.take_next(wrap));
        update_view(ui, |view| {
            view.dropped_rows += 1;
            view.revision += 1;
        });
        wait_and_settle(ui, wait);
    }

    fn announce(ui: &AppWindow, dropped: i32) {
        update_view(ui, |view| {
            view.dropped_rows += dropped;
            view.revision += 1;
        });
        settle(ui);
        // Long enough for what the viewer does once the rows are laid out.
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100));
        settle(ui);
    }

    fn newest(&self) -> String {
        format!("line {}", self.next.get() - 1)
    }
}

#[test]
fn log_chips_keep_their_shadow_and_show_their_state_by_their_fill() {
    // The chips that pick the source keep their state here; the rest are switched.
    const SOURCES: usize = 3;
    const CHIPS: [&str; 12] = [
        "gui-server-captured-output",
        "gui-log-files",
        "gui-crash-reports",
        "gui-wrap-lines",
        "gui-filter-all-levels",
        "gui-filter-error",
        "gui-filter-warn",
        "gui-filter-info",
        "gui-filter-debug",
        "gui-filter-trace",
        "gui-filter-fatal",
        "gui-filter-other",
    ];
    let ui = window();
    server_logs(&ui);
    for (name, palette) in support::built_in_palettes(&ui) {
        ui.global::<Theme>().set_palette(palette);
        let filtered = |enabled: bool| {
            move |view: &mut LogView| {
                view.wrap_lines = enabled;
                view.trace_enabled = enabled;
                view.debug_enabled = enabled;
                view.info_enabled = enabled;
                view.warn_enabled = enabled;
                view.error_enabled = enabled;
                view.fatal_enabled = enabled;
                view.other_enabled = enabled;
            }
        };
        set_view(&ui, filtered(false));
        settle(&ui);
        let off = support::fills_over_hard_shadows(&ui, &CHIPS, name);
        set_view(&ui, filtered(true));
        settle(&ui);
        let on = support::fills_over_hard_shadows(&ui, &CHIPS, name);

        for (index, chip) in CHIPS.iter().enumerate().skip(SOURCES) {
            assert_ne!(
                off[index], on[index],
                "{chip} looks the same on and off in {name}"
            );
        }
    }
}

/// Changes the view's row in place, as the controller does, which keeps the
/// viewer and where it is scrolled to.
fn update_view(ui: &AppWindow, change: impl FnOnce(&mut LogView)) {
    let views = ui.get_log_views();
    let mut view = views.row_data(0).expect("the viewer's row");
    change(&mut view);
    views.set_row_data(0, view);
}

fn wait_and_settle(ui: &AppWindow, milliseconds: u64) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(milliseconds));
    settle(ui);
}

fn numbered_chunk(index: usize, wrap: bool) -> LogChunk {
    let padding = if wrap {
        " entity data goes on and on".repeat(index % 7 * 6)
    } else {
        String::new()
    };
    LogChunk {
        text: format!("[12:00:00] [Server thread/INFO]: line {index}{padding}").into(),
        level: "info".into(),
    }
}

/// The row ending in `text` is on screen and nothing of it is cut off by the
/// edge of the output.
fn row_is_fully_visible(ui: &AppWindow, text: &str) -> bool {
    let (top, bottom) = output_edges(ui);
    console_rows(ui)
        .iter()
        .find(|row| {
            row.accessible_value()
                .is_some_and(|value| value.ends_with(text) || value.contains(&format!("{text} ")))
        })
        .is_some_and(|row| {
            let y = row.absolute_position().y;
            y >= top - 0.5 && y + row.size().height <= bottom + 0.5
        })
}

/// The output itself, whatever is drawn around it.
fn output(ui: &AppWindow) -> ElementHandle {
    ElementHandle::find_by_element_type_name(ui, "LogOutput")
        .find(|element| element.size().width > 0.0)
        .expect("the log's output")
}

/// Where the part of the output that shows rows begins and ends.
fn output_edges(ui: &AppWindow) -> (f32, f32) {
    let output = output(ui);
    let wraps = ui
        .get_log_views()
        .row_data(0)
        .is_some_and(|view| view.wrap_lines);
    let bar = if wraps { 0.0 } else { 12.0 };
    let top = output.absolute_position().y;
    (top, top + output.size().height - bar)
}

fn a_followed_log_ends_on_its_newest_line_as_each_line_arrives(wrap: bool) {
    let ui = window();
    let log = GrowingLog::show(&ui, 400, wrap, true);
    for _ in 0..5 {
        log.append(&ui, wrap);
        assert!(
            row_is_fully_visible(&ui, &log.newest()),
            "{} must be fully in view after it arrives",
            log.newest()
        );
    }
}

fn jumping_to_the_latest_line_of_a_growing_log_ends_on_the_newest_line(wrap: bool) {
    let ui = window();
    let log = GrowingLog::show(&ui, 400, wrap, false);
    log.append(&ui, wrap);
    assert!(
        !row_is_fully_visible(&ui, &log.newest()),
        "the log starts away from its end"
    );

    press_jump_to_latest(&ui);
    assert!(
        row_is_fully_visible(&ui, &log.newest()),
        "jumping must end on {}",
        log.newest()
    );

    log.append(&ui, wrap);
    assert!(
        row_is_fully_visible(&ui, &log.newest()),
        "following goes on to {}",
        log.newest()
    );
}

fn jumping_to_the_latest_line_of_a_stopped_log_ends_on_its_last_line(wrap: bool) {
    let ui = window();
    let log = GrowingLog::show(&ui, 400, wrap, false);
    press_jump_to_latest(&ui);
    assert!(
        row_is_fully_visible(&ui, &log.newest()),
        "jumping must end on {}",
        log.newest()
    );
}

fn press_jump_to_latest(ui: &AppWindow) {
    let jump = ElementHandle::find_by_accessible_label(ui, &lookup("gui-jump-latest"))
        .find(|element| element.size().width > 0.0)
        .expect("a log with more lines than fit offers a way to its end");
    jump.mock_single_click(PointerEventButton::Left);
    settle(ui);
}

/// The button over the output, which is a separate control from the one in
/// the toolbar and moves the view itself.
fn press_floating_jump_to_latest(ui: &AppWindow) {
    let buttons: Vec<_> = ElementHandle::find_by_accessible_label(ui, &lookup("gui-jump-latest"))
        .filter(|element| element.size().width > 0.0)
        .collect();
    assert!(
        buttons.len() > 1,
        "a log scrolled away from its end offers the toolbar button and the one over the output"
    );
    // Declared after the toolbar, so it is the last one found.
    buttons[buttons.len() - 1].mock_single_click(PointerEventButton::Left);
    settle(ui);
}

fn the_button_over_the_output_ends_on_the_newest_line(wrap: bool) {
    let ui = window();
    let log = GrowingLog::show(&ui, 400, wrap, false);
    log.append(&ui, wrap);
    press_floating_jump_to_latest(&ui);
    assert!(
        row_is_fully_visible(&ui, &log.newest()),
        "the button must end on {}",
        log.newest()
    );
}

#[test]
fn the_button_over_the_output_ends_on_the_newest_line_of_a_grown_log() {
    the_button_over_the_output_ends_on_the_newest_line(false);
}

#[test]
fn the_button_over_the_output_ends_on_the_newest_line_of_a_grown_wrapped_log() {
    the_button_over_the_output_ends_on_the_newest_line(true);
}

/// Wrapped rows differ in height, so the list's height moves with whichever
/// rows are built. Scrolling up must not be answered by a return to the end,
/// whether the wheel is over a row or over the scrollbar, which moves the view
/// without reporting a scroll of its own.
fn scrolling_up_a_followed_log_keeps_the_place_the_user_chose(wrap: bool, over_scrollbar: bool) {
    let ui = window();
    let log = GrowingLog::show(&ui, 400, wrap, true);
    assert!(row_is_fully_visible(&ui, &log.newest()));
    scroll_up_by_wheel(&ui, over_scrollbar);
    assert_stays_where_scrolled(&ui, &log);

    log.append(&ui, wrap);
    assert!(
        row_is_fully_visible(&ui, &log.newest()),
        "the next line takes a followed view back to the end"
    );
}

/// Six wheel notches up, over the rows or over the scrollbar strip.
fn scroll_up_by_wheel(ui: &AppWindow, over_scrollbar: bool) {
    let output = output(ui);
    let across = if over_scrollbar {
        output.size().width - 6.0
    } else {
        100.0
    };
    for _ in 0..6 {
        scroll(ui, across, 300.0);
    }
}

/// Turns the wheel by `delta` over the output, `across` from its left edge.
/// Positive is up.
fn scroll(ui: &AppWindow, across: f32, delta: f32) {
    let output = output(ui);
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(
            output.absolute_position().x + across,
            output.absolute_position().y + output.size().height / 2.0,
        ),
        delta_x: 0.0,
        delta_y: delta,
    });
    settle(ui);
}

fn assert_stays_where_scrolled(ui: &AppWindow, log: &GrowingLog) {
    assert!(
        !row_is_fully_visible(ui, &log.newest()),
        "the view went back to the end under the user's scrolling"
    );
    settle(ui);
    assert!(
        !row_is_fully_visible(ui, &log.newest()),
        "the view must stay where the user scrolled to"
    );
}

/// The rows going away and coming back while the view is still settling on a
/// line must not leave it holding on to the end afterwards.
#[test]
fn a_followed_wrapped_log_keeps_the_place_the_user_chose_after_its_rows_came_back() {
    let ui = window();
    let log = GrowingLog::show(&ui, 400, true, true);
    log.roll_within(&ui, true, 0);
    let shown = ui
        .get_log_views()
        .row_data(0)
        .expect("the viewer's row")
        .chunks;
    set_view(&ui, |view| {
        view.chunks = ModelRc::new(VecModel::<LogChunk>::default());
        view.revision += 1;
    });
    settle(&ui);
    set_view(&ui, |view| {
        view.chunks = shown;
        view.revision += 1;
    });
    wait_and_settle(&ui, 100);
    settle(&ui);

    scroll_up_by_wheel(&ui, false);
    assert_stays_where_scrolled(&ui, &log);
}

#[test]
fn scrolling_up_a_followed_log_keeps_the_place_the_user_chose_when_lines_are_short() {
    scrolling_up_a_followed_log_keeps_the_place_the_user_chose(false, false);
}

#[test]
fn scrolling_up_a_followed_wrapped_log_keeps_the_place_the_user_chose() {
    scrolling_up_a_followed_log_keeps_the_place_the_user_chose(true, false);
}

#[test]
fn scrolling_a_followed_wrapped_log_by_its_scrollbar_keeps_the_place_the_user_chose() {
    scrolling_up_a_followed_log_keeps_the_place_the_user_chose(true, true);
}

/// A log whose oldest output is deleted as new output arrives keeps its number
/// of rows while the lines move.
fn a_followed_log_losing_its_oldest_lines_ends_on_its_newest_line(wrap: bool) {
    let ui = window();
    let log = GrowingLog::show(&ui, 400, wrap, true);
    for _ in 0..5 {
        log.roll(&ui, wrap);
        assert!(
            row_is_fully_visible(&ui, &log.newest()),
            "{} must be fully in view after it replaces the oldest line",
            log.newest()
        );
    }
}

/// Lines arriving faster than the view finishes with the one before must each
/// be followed through to the end, not only the first.
fn a_followed_log_ends_on_its_newest_line_when_lines_arrive_in_quick_succession(wrap: bool) {
    let ui = window();
    let log = GrowingLog::show(&ui, 400, wrap, true);
    log.roll_within(&ui, wrap, 0);
    wait_and_settle(&ui, 40);
    log.roll_within(&ui, wrap, 30);
    wait_and_settle(&ui, 100);
    assert!(
        row_is_fully_visible(&ui, &log.newest()),
        "{} must be in view once the view has settled",
        log.newest()
    );
}

#[test]
fn a_followed_log_ends_on_its_newest_line_when_lines_arrive_in_quick_succession_and_are_short() {
    a_followed_log_ends_on_its_newest_line_when_lines_arrive_in_quick_succession(false);
}

#[test]
fn a_followed_wrapped_log_ends_on_its_newest_line_when_lines_arrive_in_quick_succession() {
    a_followed_log_ends_on_its_newest_line_when_lines_arrive_in_quick_succession(true);
}

#[test]
fn a_followed_log_losing_its_oldest_lines_ends_on_its_newest_line_when_lines_are_short() {
    a_followed_log_losing_its_oldest_lines_ends_on_its_newest_line(false);
}

#[test]
fn a_followed_wrapped_log_losing_its_oldest_lines_ends_on_its_newest_line() {
    a_followed_log_losing_its_oldest_lines_ends_on_its_newest_line(true);
}

#[test]
fn a_followed_log_ends_on_its_newest_line() {
    a_followed_log_ends_on_its_newest_line_as_each_line_arrives(false);
}

#[test]
fn a_followed_wrapped_log_ends_on_its_newest_line() {
    a_followed_log_ends_on_its_newest_line_as_each_line_arrives(true);
}

#[test]
fn jumping_to_the_latest_line_of_a_growing_log_ends_on_it() {
    jumping_to_the_latest_line_of_a_growing_log_ends_on_the_newest_line(false);
}

#[test]
fn jumping_to_the_latest_line_of_a_growing_wrapped_log_ends_on_it() {
    jumping_to_the_latest_line_of_a_growing_log_ends_on_the_newest_line(true);
}

#[test]
fn jumping_to_the_latest_line_of_a_stopped_log_ends_on_it() {
    jumping_to_the_latest_line_of_a_stopped_log_ends_on_its_last_line(false);
}

#[test]
fn jumping_to_the_latest_line_of_a_stopped_wrapped_log_ends_on_it() {
    jumping_to_the_latest_line_of_a_stopped_log_ends_on_its_last_line(true);
}

/// A log with more rows than a pixel position could tell apart.
struct EndlessRows {
    count: usize,
    read: Rc<Cell<usize>>,
}

impl Model for EndlessRows {
    type Data = LogChunk;

    fn row_count(&self) -> usize {
        self.count
    }

    fn row_data(&self, row: usize) -> Option<LogChunk> {
        self.read.set(self.read.get() + 1);
        (row < self.count).then(|| numbered_chunk(row, false))
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &()
    }
}

const ENDLESS: usize = 40_000_000;

/// Shows a log of `count` rows at its end, and counts the rows it reads.
fn show_endless_log(ui: &AppWindow, count: usize, wrap: bool) -> Rc<Cell<usize>> {
    let read = Rc::new(Cell::new(0));
    let rows = EndlessRows {
        count,
        read: Rc::clone(&read),
    };
    server_logs(ui);
    set_view(ui, |view| {
        view.chunks = ModelRc::new(rows);
        view.has_content = true;
        view.follow = false;
        view.wrap_lines = wrap;
    });
    settle(ui);
    read
}

fn shown_lines(ui: &AppWindow) -> Vec<i32> {
    console_rows(ui).iter().map(line_of).collect()
}

/// The rows in view stand right under one another, each on its own line.
fn assert_rows_are_consecutive(ui: &AppWindow) {
    let rows = console_rows(ui);
    assert!(rows.len() > 10, "the output is full of rows");
    for pair in rows.windows(2) {
        assert_eq!(line_of(&pair[1]), line_of(&pair[0]) + 1);
        let below = pair[1].absolute_position().y - pair[0].absolute_position().y;
        assert!((below - pair[0].size().height - 8.0).abs() < 1.0, "{below}");
    }
}

fn a_log_of_any_size_shows_its_first_and_its_last_line(wrap: bool) {
    let last = i32::try_from(ENDLESS).expect("a row number") - 1;
    let ui = window();
    let read = show_endless_log(&ui, ENDLESS, wrap);
    assert_eq!(shown_lines(&ui).last(), Some(&last));
    assert_rows_are_consecutive(&ui);

    // One notch at a time moves by whole rows even this far down.
    let before = shown_lines(&ui)[0];
    scroll(&ui, 100.0, 60.0);
    let after = shown_lines(&ui)[0];
    assert!(after < before && before - after < 5, "{before} to {after}");
    assert_rows_are_consecutive(&ui);

    let row = console_rows(&ui).remove(3);
    press(&ui, center(&row));
    release(&ui, center(&row));
    key(&ui, &SharedString::from(slint::platform::Key::Home));
    settle(&ui);
    assert_eq!(shown_lines(&ui)[0], 0);
    assert_rows_are_consecutive(&ui);
    scroll(&ui, 100.0, 60.0);
    assert_eq!(shown_lines(&ui)[0], 0, "there is nothing above the first");

    scroll(&ui, 100.0, -60.0);
    assert!((1..5).contains(&shown_lines(&ui)[0]));
    key(&ui, &SharedString::from(slint::platform::Key::End));
    settle(&ui);
    assert_eq!(shown_lines(&ui).last(), Some(&last));
    assert!(read.get() < 20_000, "{} rows were read", read.get());
}

#[test]
fn a_log_of_any_size_shows_every_line_from_its_first_to_its_last() {
    a_log_of_any_size_shows_its_first_and_its_last_line(false);
}

#[test]
fn a_wrapped_log_of_any_size_shows_every_line_from_its_first_to_its_last() {
    a_log_of_any_size_shows_its_first_and_its_last_line(true);
}

/// Row numbers this large are only right if none is rounded on the way.
#[test]
fn the_last_line_is_drawn_and_selected_exactly_whatever_the_number_of_lines() {
    let ui = window();
    let points: Rc<RefCell<Vec<i32>>> = Rc::default();
    let record = Rc::clone(&points);
    ui.on_log_select_at(move |_, row, _, _| record.borrow_mut().push(row));
    for count in (ENDLESS..ENDLESS + 5).chain(2_000_000_001..2_000_000_006) {
        show_endless_log(&ui, count, false);
        let last = i32::try_from(count).expect("a row number") - 1;
        assert_eq!(shown_lines(&ui).last(), Some(&last), "of {count}");
        assert_rows_are_consecutive(&ui);

        points.borrow_mut().clear();
        let rows = console_rows(&ui);
        drag(&ui, &rows[rows.len() - 4], &rows[rows.len() - 1]);
        let points = points.borrow();
        assert_eq!(points.first(), Some(&(last - 3)));
        assert_eq!(points.last(), Some(&last));
    }
}

#[test]
fn the_scrollbar_reaches_the_first_the_middle_and_the_last_line() {
    let ui = window();
    show_endless_log(&ui, ENDLESS, false);
    let (top, bottom) = output_edges(&ui);
    let output = output(&ui);
    let x = output.absolute_position().x + output.size().width - 6.0;
    let last = i32::try_from(ENDLESS).expect("a row number") - 1;

    press(&ui, LogicalPosition::new(x, bottom - 2.0));
    for (y, expected) in [
        (top - 50.0, 0),
        (f32::midpoint(top, bottom), last / 2),
        (bottom + 50.0, last),
    ] {
        let position = LogicalPosition::new(x, y);
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        settle(&ui);
        let lines = shown_lines(&ui);
        let nearest = if expected == last {
            lines[lines.len() - 1]
        } else {
            lines[0]
        };
        assert!(
            (nearest - expected).abs() < last / 10,
            "{nearest} for {expected}"
        );
        if expected != last / 2 {
            assert_eq!(nearest, expected);
        }
    }
}

/// A wrapped log scrolls by what its rows really measure, so going up and back
/// down ends where it began.
#[test]
fn scrolling_a_wrapped_log_up_and_down_again_returns_to_the_same_place() {
    let ui = window();
    GrowingLog::show(&ui, 400, true, false);
    let place = |ui: &AppWindow| {
        let row = console_rows(ui).remove(1);
        (line_of(&row), row.absolute_position().y)
    };
    let before = place(&ui);
    for delta in [300.0, 300.0, 70.0, -300.0, -70.0, -300.0] {
        scroll(&ui, 100.0, delta);
    }
    let after = place(&ui);
    assert_eq!(after.0, before.0);
    assert!((after.1 - before.1).abs() < 1.0, "{before:?} to {after:?}");
}

/// While a saved log is still being read its rows keep arriving at the end,
/// and the view stays on the newest unless it was scrolled away.
#[test]
fn a_log_still_being_read_stays_at_its_end_unless_it_was_scrolled() {
    let ui = window();
    let log = GrowingLog::show(&ui, 100, false, true);
    update_view(&ui, |view| {
        view.follow = false;
        view.reading = true;
    });
    log.append(&ui, false);
    assert!(row_is_fully_visible(&ui, &log.newest()));

    scroll_up_by_wheel(&ui, false);
    let shown = shown_lines(&ui);
    log.append(&ui, false);
    assert_eq!(shown_lines(&ui), shown);
}

#[test]
fn a_log_without_matching_lines_says_so_and_a_log_being_read_says_how_far_it_got() {
    let ui = window();
    server_logs(&ui);
    set_view(&ui, |view| {
        view.has_content = true;
        view.narrowed = true;
    });
    settle(&ui);
    let shows = |ui: &AppWindow, text: &str| {
        ElementHandle::find_by_accessible_label(ui, text).any(|element| element.size().width > 0.0)
    };
    assert!(shows(&ui, &lookup("gui-log-nothing-shown")));

    let progress = lookup_args("gui-log-reading", [("percent", Arg::from(40))]);
    let text = progress.clone();
    set_view(&ui, |view| {
        view.reading = true;
        view.progress = text.into();
    });
    settle(&ui);
    assert!(shows(&ui, &progress));
    let copy = ElementHandle::find_by_accessible_label(&ui, &lookup("gui-copy-whole-log"))
        .next()
        .expect("the button");
    assert_eq!(copy.accessible_enabled(), Some(false), "only part was read");

    set_view(&ui, |view| {
        view.reading = false;
        view.failure = "That file is no longer there.".into();
    });
    settle(&ui);
    assert!(shows(&ui, &lookup("gui-log-unreadable")));
    assert!(shows(&ui, "That file is no longer there."));
}

/// The three ways one entity's logs are read, on one tab.
#[test]
fn server_logs_distinguish_captured_output_from_saved_files_and_crash_reports() {
    let ui = window();
    let opened: Rc<RefCell<Vec<(i32, String)>>> = Rc::default();
    let record = Rc::clone(&opened);
    ui.on_log_open_file(move |pane, name| record.borrow_mut().push((pane, name.to_string())));
    let shown: Rc<RefCell<Vec<(i32, String)>>> = Rc::default();
    let record = Rc::clone(&shown);
    let weak = ui.as_weak();
    ui.on_log_show(move |pane, mode| {
        record.borrow_mut().push((pane, mode.to_string()));
        if let Some(ui) = weak.upgrade() {
            set_view(&ui, |view| view.mode = mode);
        }
    });

    server_logs(&ui);
    settle(&ui);

    for chip in [
        "gui-server-captured-output",
        "gui-log-files",
        "gui-crash-reports",
    ] {
        assert!(
            ElementHandle::find_by_accessible_label(&ui, &lookup(chip))
                .next()
                .is_some(),
            "{chip} is not offered on a server's Logs tab"
        );
    }

    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-log-files"))
        .next()
        .expect("the saved logs chip")
        .mock_single_click(PointerEventButton::Left);
    assert_eq!(shown.borrow().as_slice(), [(1, "files".to_owned())]);

    set_view(&ui, |view| {
        view.files = ModelRc::new(VecModel::from(vec![log_file()]));
    });
    settle(&ui);
    ElementHandle::find_by_accessible_label(&ui, "2026-08-30-1.log.gz")
        .next()
        .expect("the list holds the file")
        .mock_single_click(PointerEventButton::Left);

    assert_eq!(
        opened.borrow().as_slice(),
        [(1, "2026-08-30-1.log.gz".to_owned())],
        "a saved log is opened in the pane's own viewer"
    );
}

/// A saved log is read through the same viewer, so it has the same filters.
#[test]
fn a_saved_log_is_filterable_like_the_live_one() {
    let ui = window();
    let levels: Rc<RefCell<Vec<String>>> = Rc::default();
    let record = Rc::clone(&levels);
    ui.on_log_set_level(move |_, level, _| record.borrow_mut().push(level.to_string()));

    server_logs(&ui);
    set_view(&ui, |view| {
        view.mode = "files".into();
        view.file = "2026-08-30-1.log.gz".into();
        view.files = ModelRc::new(VecModel::from(vec![log_file()]));
        view.chunks = chunks(6);
        view.has_content = true;
    });
    settle(&ui);

    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-filter-error"))
        .next()
        .expect("a saved log has the level filters the live one has")
        .mock_single_click(PointerEventButton::Left);

    assert_eq!(levels.borrow().as_slice(), ["error"]);
}

/// Saved logs are searched from the tab's header, as crash reports are, before
/// and after one is opened, and the opened log does not bring a second field.
#[test]
fn saved_logs_are_searched_from_the_header_like_crash_reports() {
    let ui = window();
    let searches: Rc<RefCell<Vec<(i32, String)>>> = Rc::default();
    let record = Rc::clone(&searches);
    ui.on_log_search(move |pane, query| record.borrow_mut().push((pane, query.to_string())));
    let fields = |ui: &AppWindow, message: &str| {
        ElementHandle::find_by_accessible_label(ui, &lookup(message))
            .filter(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
            .count()
    };
    let find = |ui: &AppWindow| {
        ElementHandle::find_by_accessible_label(ui, &lookup("gui-find"))
            .find(|element| element.size().width > 0.0)
            .expect("a Find button")
    };

    server_logs(&ui);
    set_view(&ui, |view| {
        view.mode = "files".into();
        view.files = ModelRc::new(VecModel::from(vec![log_file()]));
    });
    settle(&ui);
    assert_eq!(fields(&ui, "gui-search-open-log"), 1);
    assert_eq!(find(&ui).accessible_enabled(), Some(false));

    set_view(&ui, |view| {
        view.file = "2026-08-30-1.log.gz".into();
        view.chunks = chunks(6);
        view.has_content = true;
    });
    settle(&ui);
    assert_eq!(fields(&ui, "gui-search-open-log"), 1);
    assert_eq!(fields(&ui, "gui-search-log"), 0);
    ElementHandle::find_by_accessible_label(&ui, &lookup("gui-search-open-log"))
        .find(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
        .expect("the search field")
        .mock_single_click(PointerEventButton::Left);
    for character in "line 3".chars() {
        key(&ui, &character.to_string());
    }
    find(&ui).mock_single_click(PointerEventButton::Left);
    assert_eq!(searches.borrow().as_slice(), [(1, "line 3".to_owned())]);

    // The captured output keeps the search of its own viewer.
    set_view(&ui, |view| view.mode = "live".into());
    settle(&ui);
    assert_eq!(fields(&ui, "gui-search-open-log"), 0);
    assert_eq!(fields(&ui, "gui-search-log"), 1);
}

/// The live log's Find stays a button beside its search field rather than
/// taking the toolbar's spare width, on a client and a server.
#[test]
fn the_live_log_find_button_keeps_its_own_width() {
    let ui = window();
    for server_host in [true, false] {
        if server_host {
            server_logs(&ui);
        } else {
            support::show_client(&ui, client(), "Logs");
            set_view(&ui, |view| view.mode = "live".into());
        }
        settle(&ui);
        let field = ElementHandle::find_by_accessible_label(&ui, &lookup("gui-search-log"))
            .find(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
            .expect("the search field");
        let find = ElementHandle::find_by_accessible_label(&ui, &lookup("gui-find"))
            .find(|element| element.size().width > 0.0)
            .expect("a Find button");
        assert!(
            find.size().width < field.size().width,
            "server: {server_host}: Find is {}px beside a {}px field",
            find.size().width,
            field.size().width
        );
    }
}

/// A drag that leaves the row it began on has to reach the rows below it.
///
/// This is the arithmetic that replaces a text item's own selection, which can
/// never cross the element it belongs to: with every row one line of the same
/// height, the row under the pointer is the pressed row plus a count of row
/// heights. Only a rendered window can say whether that holds.
#[test]
fn a_drag_from_one_console_line_reaches_the_lines_below_it() {
    let ui = window();
    let points: Rc<RefCell<Vec<(i32, i32, bool)>>> = Rc::default();
    let record = Rc::clone(&points);
    ui.on_log_select_at(move |_, row, column, extend| {
        record.borrow_mut().push((row, column, extend));
    });

    server_console(&ui);
    settle(&ui);

    let rows = console_rows(&ui);
    assert!(
        rows.len() > 4,
        "the console has to have rows to drag across"
    );
    let pressed = line_of(&rows[1]);
    drag(&ui, &rows[1], &rows[4]);

    let points = points.borrow();
    let (first_row, _, extend) = *points.first().expect("the press selects a point");
    assert_eq!(
        first_row, pressed,
        "the press lands on the row it was made on"
    );
    assert!(!extend, "a press without shift starts a new selection");

    let (last_row, _, extend) = *points.last().expect("the drag moves the other end");
    assert_eq!(
        last_row,
        pressed + 3,
        "a drag three rows down must reach three rows down"
    );
    assert!(extend, "a drag moves one end and leaves the anchor alone");
}

/// The press has to reach the row's own area rather than the text item, which
/// would otherwise begin a selection that can never leave one line.
#[test]
fn pressing_a_console_line_selects_at_the_column_under_the_pointer() {
    let ui = window();
    let points: Rc<RefCell<Vec<(i32, i32, bool)>>> = Rc::default();
    let record = Rc::clone(&points);
    ui.on_log_select_at(move |_, row, column, extend| {
        record.borrow_mut().push((row, column, extend));
    });

    server_console(&ui);
    settle(&ui);

    let rows = console_rows(&ui);
    let row = &rows[2];
    // Well inside the line, so the column is a real one rather than clamped.
    let position = LogicalPosition::new(
        row.absolute_position().x + 120.0,
        row.absolute_position().y + row.size().height / 2.0,
    );
    press(&ui, position);
    release(&ui, position);

    let (index, column, _) = *points.borrow().first().expect("the press is reported");
    assert_eq!(index, line_of(row));
    assert!(
        column > 0,
        "a press inside a line must name a column, not the start of it"
    );
}

/// Wrapping turns one line into several, and the row that holds it has to grow
/// with it. A row fixed at one line's height sits under the text of the row
/// above, which is what a wrapped log looked like.
#[test]
fn wrapped_log_rows_do_not_overlap_the_rows_above_them() {
    let ui = window();
    server_console(&ui);
    set_view(&ui, |view| {
        view.chunks = long_chunks(20);
        view.wrap_lines = true;
    });
    settle(&ui);

    let rows = console_rows(&ui);
    assert!(rows.len() > 2, "the console has to have rows to compare");
    let mut wrapped = false;
    for pair in rows.windows(2) {
        let (above, below) = (&pair[0], &pair[1]);
        wrapped |= above.size().height > 2.0 * one_line_height(&ui);
        assert!(
            below.absolute_position().y + 0.5 >= above.absolute_position().y + above.size().height,
            "a wrapped row must reach its own bottom before the next one starts"
        );
    }
    assert!(
        wrapped,
        "the fixture has to be wide enough to actually wrap, or this proves nothing"
    );
}

/// A log wider than the view has to be reachable sideways.
#[test]
fn an_unwrapped_log_can_be_scrolled_past_the_right_edge() {
    let ui = window();
    server_console(&ui);
    set_view(&ui, |view| {
        view.chunks = long_chunks(20);
        view.wrap_lines = false;
        view.content_columns = 600;
    });
    settle(&ui);

    let rows = console_rows(&ui);
    let widest = rows
        .iter()
        .map(|row| row.size().width)
        .fold(0.0_f32, f32::max);
    assert!(
        f64::from(widest) > f64::from(ui.window().size().width),
        "an unwrapped line must extend past the view, or there is nothing to scroll to"
    );
}

/// The keyboard half of the console's selection. Whether a shortcut reaches the
/// handler depends on something holding focus, which only a real window can say.
#[test]
fn ctrl_c_and_ctrl_a_reach_the_console() {
    let ui = window();
    let copied: Rc<RefCell<usize>> = Rc::default();
    let record = Rc::clone(&copied);
    ui.on_log_copy_selection(move |_| *record.borrow_mut() += 1);
    let all: Rc<RefCell<usize>> = Rc::default();
    let record = Rc::clone(&all);
    ui.on_log_select_all(move |_| *record.borrow_mut() += 1);

    server_console(&ui);
    settle(&ui);

    // Pressing inside the log is what gives the console the keyboard, exactly
    // as it does for a user.
    let rows = console_rows(&ui);
    press(&ui, center(&rows[1]));
    release(&ui, center(&rows[1]));
    settle(&ui);

    hold_control(&ui);
    key(&ui, "c");
    assert_eq!(*copied.borrow(), 1, "Ctrl+C copies the selection");
    key(&ui, "a");
    assert_eq!(*all.borrow(), 1, "Ctrl+A selects everything shown");
    release_control(&ui);

    // Without the modifier the same letters are ordinary text and must not act.
    key(&ui, "c");
    assert_eq!(*copied.borrow(), 1, "an unmodified c is not a shortcut");
}

/// A right-click on a line offers the selection commands, and leaves the
/// selection alone so that Copy selection can copy what the pointer is over.
#[test]
fn right_clicking_a_console_line_offers_the_selection_commands() {
    let ui = window();
    let selected: Rc<RefCell<Vec<(i32, i32, bool)>>> = Rc::default();
    let record = Rc::clone(&selected);
    ui.on_log_select_at(move |_, row, column, extend| {
        record.borrow_mut().push((row, column, extend));
    });
    let all: Rc<RefCell<usize>> = Rc::default();
    let record = Rc::clone(&all);
    ui.on_log_select_all(move |_| *record.borrow_mut() += 1);
    let copied: Rc<RefCell<usize>> = Rc::default();
    let record = Rc::clone(&copied);
    ui.on_log_copy_selection(move |_| *record.borrow_mut() += 1);

    server_console(&ui);
    settle(&ui);
    assert!(menu_entry(&ui, "gui-select-all").is_none());

    let rows = console_rows(&ui);
    let origin = LogicalPosition::new(
        rows[2].absolute_position().x + 120.0,
        rows[2].absolute_position().y + rows[2].size().height / 2.0,
    );
    right_click(&ui, origin);

    assert!(
        selected.borrow().is_empty(),
        "a right-click does not move the selection"
    );
    let copy = menu_entry(&ui, "gui-copy-selection").expect("the menu offers Copy selection");
    click_in_menu(&ui, origin, &copy);
    assert_eq!(
        *copied.borrow(),
        0,
        "nothing is selected, so there is nothing to copy"
    );

    let every = menu_entry(&ui, "gui-select-all").expect("the menu offers Select all");
    click_in_menu(&ui, origin, &every);
    assert_eq!(*all.borrow(), 1);
    assert!(
        menu_entry(&ui, "gui-select-all").is_none(),
        "choosing an entry closes the menu"
    );
}

/// A report is read-only text with its own menu, opened by the pointer or, with
/// the text focused, by the menu key.
#[test]
fn an_open_crash_report_offers_its_menu_to_the_pointer_and_to_the_menu_key() {
    let ui = window();
    server_logs(&ui);
    set_view(&ui, |view| {
        view.files = ModelRc::new(VecModel::from(vec![log_file()]));
        view.mode = "crashes".into();
        view.file = "2026-08-30-1.log.gz".into();
        view.report = "    at net.minecraft.server.Main.main(Main.java:125)\n"
            .repeat(20)
            .into();
    });
    settle(&ui);

    let report = ElementHandle::find_by_element_type_name(&ui, "SelectableText")
        .find(|element| element.size().width > 0.0)
        .expect("the report is shown");
    let inside = LogicalPosition::new(
        report.absolute_position().x + 60.0,
        report.absolute_position().y + 60.0,
    );
    right_click(&ui, inside);
    assert!(
        menu_entry(&ui, "gui-select-all").is_some(),
        "a right-click on the report opens its menu"
    );
    key(&ui, &char::from(slint::platform::Key::Escape).to_string());
    settle(&ui);
    assert!(menu_entry(&ui, "gui-select-all").is_none());

    // A press in the text gives it the keyboard.
    press(&ui, inside);
    release(&ui, inside);
    settle(&ui);
    key(&ui, &char::from(slint::platform::Key::Menu).to_string());
    settle(&ui);
    assert!(
        menu_entry(&ui, "gui-select-all").is_some(),
        "the menu key opens it from the keyboard"
    );
}

fn right_click(ui: &AppWindow, position: LogicalPosition) {
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Right,
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Right,
    });
    settle(ui);
}

/// A row of an open menu, which is a button carrying the entry's label.
fn menu_entry(ui: &AppWindow, label: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, &lookup(label)).find(|element| {
        element.accessible_role() == Some(AccessibleRole::Button) && element.size().width > 0.0
    })
}

/// Presses the middle of a row of a menu opened at `origin`. A popup's elements
/// report their positions from the popup's own corner.
fn click_in_menu(ui: &AppWindow, origin: LogicalPosition, row: &ElementHandle) {
    let position = LogicalPosition::new(
        origin.x + row.absolute_position().x + row.size().width / 2.0,
        origin.y + row.absolute_position().y + row.size().height / 2.0,
    );
    press(ui, position);
    release(ui, position);
    settle(ui);
}

/// A double click selects the word under it, which is how an id gets copied.
#[test]
fn double_clicking_a_console_line_selects_the_word_under_it() {
    let ui = window();
    let words: Rc<RefCell<Vec<(i32, i32)>>> = Rc::default();
    let record = Rc::clone(&words);
    ui.on_log_select_word_at(move |_, row, column| record.borrow_mut().push((row, column)));

    server_console(&ui);
    settle(&ui);

    let rows = console_rows(&ui);
    let position = LogicalPosition::new(
        rows[2].absolute_position().x + 120.0,
        rows[2].absolute_position().y + rows[2].size().height / 2.0,
    );
    for _ in 0..2 {
        press(&ui, position);
        release(&ui, position);
    }

    let words = words.borrow();
    let (row, column) = *words.last().expect("the double click is reported");
    assert_eq!(row, line_of(&rows[2]));
    assert!(
        column > 0,
        "the word is taken at the column under the pointer"
    );
}

#[test]
fn console_gives_extra_height_to_output_and_offers_each_lifecycle_action_once() {
    let ui = window();
    server_console(&ui);
    running_console(&ui);
    for split in [false, true] {
        if split {
            let mut second = support::pane(2, 0, "Console");
            second.column = 1;
            ui.set_workspace_panes(ModelRc::new(VecModel::from(vec![
                support::pane(1, 0, "Console"),
                second,
            ])));
        }
        for size in [PhysicalSize::new(1480, 900), PhysicalSize::new(1480, 1200)] {
            ui.window().set_size(size);
            settle(&ui);
            let expected = if split { 2 } else { 1 };
            for action in ["gui-restart", "gui-stop", "gui-kill"] {
                let count = ElementHandle::find_by_element_type_name(&ui, "AppButton")
                    .filter(|element| {
                        element
                            .accessible_label()
                            .is_some_and(|label| label.starts_with(&lookup(action)))
                    })
                    .filter(|element| element.size().width > 0.0)
                    .count();
                assert_eq!(count, expected, "{action} appears once per pane");
            }
            let viewers: Vec<_> = ElementHandle::find_by_element_type_name(&ui, "LiveLogViewer")
                .filter(|element| element.size().width > 0.0)
                .collect();
            assert_eq!(viewers.len(), expected);
            for viewer in viewers {
                assert!(
                    viewer.absolute_position().y < 400.0,
                    "console header must stay compact: {:?}",
                    viewer.absolute_position()
                );
                assert!(
                    viewer.size().height
                        > f32::from(u16::try_from(size.height).expect("test window height")) * 0.5,
                    "output should receive the spare height: {:?}",
                    viewer.size()
                );
            }
        }
    }
}

#[test]
fn enter_and_send_clear_the_command_only_after_confirmed_delivery() {
    let ui = window();
    server_console(&ui);
    running_console(&ui);
    let sent = record_console_commands(&ui);
    settle(&ui);
    for click_send in [false, true] {
        let field = command_inputs(&ui).remove(0);
        field.mock_single_click(PointerEventButton::Left);
        key(&ui, "list");
        if click_send {
            ElementHandle::find_by_accessible_label(&ui, &lookup("gui-send"))
                .next()
                .expect("send")
                .mock_single_click(PointerEventButton::Left);
        } else {
            key(&ui, &SharedString::from(slint::platform::Key::Return));
        }
        settle(&ui);
        assert_eq!(field.accessible_value().as_deref(), Some("list"));
        assert!(!support::host(&ui, 0).server.can_send_command);
        complete_console_command(&ui, true);
        assert_eq!(field.accessible_value().as_deref(), Some(""));
    }
    assert_eq!(sent.borrow().as_slice(), ["list", "list"]);
}

#[test]
fn console_failure_preserves_text_and_another_panes_delivery_cannot_clear_it() {
    let ui = window();
    server_console(&ui);
    running_console(&ui);
    let mut second = support::pane(2, 0, "Console");
    second.column = 1;
    ui.set_workspace_panes(ModelRc::new(VecModel::from(vec![
        support::pane(1, 0, "Console"),
        second,
    ])));
    let sent = record_console_commands(&ui);
    settle(&ui);
    let fields = command_inputs(&ui);
    assert_eq!(fields.len(), 2);
    for field in &fields {
        field.mock_single_click(PointerEventButton::Left);
        key(&ui, "list");
    }
    fields[0].mock_single_click(PointerEventButton::Left);
    key(&ui, &SharedString::from(slint::platform::Key::Return));
    complete_console_command(&ui, false);
    assert_eq!(fields[0].accessible_value().as_deref(), Some("list"));
    fields[1].mock_single_click(PointerEventButton::Left);
    key(&ui, &SharedString::from(slint::platform::Key::Return));
    complete_console_command(&ui, true);
    assert_eq!(fields[1].accessible_value().as_deref(), Some(""));
    assert_eq!(fields[0].accessible_value().as_deref(), Some("list"));
    assert_eq!(sent.borrow().as_slice(), ["list", "list"]);

    // A request refused before queueing must not wait for another pane's receipt.
    ui.on_server_console(|_, _| false);
    fields[0].mock_single_click(PointerEventButton::Left);
    key(&ui, &SharedString::from(slint::platform::Key::Return));
    let accepted = record_console_commands(&ui);
    fields[1].mock_single_click(PointerEventButton::Left);
    key(&ui, "list");
    key(&ui, &SharedString::from(slint::platform::Key::Return));
    complete_console_command(&ui, true);
    assert_eq!(fields[0].accessible_value().as_deref(), Some("list"));
    assert_eq!(fields[1].accessible_value().as_deref(), Some(""));
    assert_eq!(accepted.borrow().as_slice(), ["list"]);
}

fn running_console(ui: &AppWindow) {
    support::update_host(ui, 0, |host| {
        host.server.state = "Running".into();
        host.server.state_kind = "running".into();
        host.server.state_detail = "Controlled by Ephervex".into();
        host.server.can_start = false;
        host.server.can_stop = true;
        host.server.can_restart = true;
        host.server.can_kill = true;
        host.server.can_send_command = true;
    });
}

fn record_console_commands(ui: &AppWindow) -> Rc<RefCell<Vec<String>>> {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let weak = ui.as_weak();
    ui.on_server_console(move |server, command| {
        assert_eq!(server, "repro-server");
        sink.borrow_mut().push(command.to_string());
        if let Some(ui) = weak.upgrade() {
            support::update_host(&ui, 0, |host| host.server.can_send_command = false);
        }
        true
    });
    sent
}

fn complete_console_command(ui: &AppWindow, delivered: bool) {
    support::update_host(ui, 0, |host| {
        host.server.console_completion += 1;
        host.server.console_delivered = delivered;
        host.server.can_send_command = true;
    });
    settle(ui);
}

fn command_inputs(ui: &AppWindow) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, &lookup("gui-enter-server-command"))
        .flat_map(|field| {
            field
                .query_descendants()
                .match_inherits("TextInput")
                .find_all()
        })
        .collect()
}

fn hold_control(ui: &AppWindow) {
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Control.into(),
    });
}

fn release_control(ui: &AppWindow) {
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: slint::platform::Key::Control.into(),
    });
}

fn key(ui: &AppWindow, text: &str) {
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.into() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: text.into() });
}

/// Whether a row ending in `text` is currently built, which in a virtualized
/// list means it is on screen.
fn shows_line(ui: &AppWindow, text: &str) -> bool {
    console_rows(ui).iter().any(|row| {
        row.accessible_value()
            .is_some_and(|value| value.ends_with(text))
    })
}

/// The rows of which anything is in view, in order.
fn console_rows(ui: &AppWindow) -> Vec<ElementHandle> {
    let (top, bottom) = output_edges(ui);
    ElementHandle::find_by_accessible_label(ui, &lookup("gui-log-output-block"))
        .filter(|row| {
            let y = row.absolute_position().y;
            row.size().height > 0.0 && y + row.size().height > top + 5.0 && y < bottom - 5.0
        })
        .filter(|row| row.accessible_value().is_some_and(|text| !text.is_empty()))
        .collect()
}

/// The number of the line a row shows, which is also its place in the log.
fn line_of(row: &ElementHandle) -> i32 {
    let text = row.accessible_value().expect("a row has text");
    let (_, number) = text.rsplit_once("line ").expect("a numbered line");
    let digits: String = number.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().expect("a number")
}

fn drag(ui: &AppWindow, from: &ElementHandle, to: &ElementHandle) {
    press(ui, center(from));
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: center(to),
    });
    release(ui, center(to));
}

fn center(element: &ElementHandle) -> LogicalPosition {
    LogicalPosition::new(
        element.absolute_position().x + element.size().width / 2.0,
        element.absolute_position().y + element.size().height / 2.0,
    )
}

fn press(ui: &AppWindow, position: LogicalPosition) {
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
}

fn release(ui: &AppWindow, position: LogicalPosition) {
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

/// The server workspace, on its Console tab, with output to select.
fn server_console(ui: &AppWindow) {
    support::show_server(ui, server(), "Console");
    set_view(ui, |view| {
        view.chunks = chunks(40);
        view.has_content = true;
        view.follow = false;
    });
}

/// Changes the one pane's log view, as its viewer renders it.
fn set_view(ui: &AppWindow, change: impl FnOnce(&mut LogView)) {
    let views = ui.get_log_views();
    let mut view = views.row_data(0).unwrap_or_else(|| LogView {
        mode: "live".into(),
        follow: true,
        selection_start_row: -1,
        selection_end_row: -1,
        ..LogView::default()
    });
    change(&mut view);
    ui.set_log_views(ModelRc::new(VecModel::from(vec![view])));
}

/// The server workspace, on its Logs tab.
/// Saved logs and crash reports are the same shape of view, read by switching
/// between two chips. A search row above only one of them makes its list and
/// its viewer start lower, so the panes jump when the chip is pressed.
#[test]
fn saved_logs_and_crash_reports_start_at_the_same_height() {
    let ui = window();
    server_logs(&ui);
    set_view(&ui, |view| {
        view.files = ModelRc::new(VecModel::from(vec![log_file()]));
        view.mode = "files".into();
    });
    settle(&ui);
    let logs = file_list_top(&ui);

    set_view(&ui, |view| view.mode = "crashes".into());
    settle(&ui);
    let crashes = file_list_top(&ui);

    assert!(
        (logs - crashes).abs() < 1.0,
        "saved logs start at {logs}px and crash reports at {crashes}px"
    );
}

/// A crash report far taller than the pane scrolls inside its own viewer. The
/// sub-tab stays where it was before the report was opened, and the report
/// ends where the file list beside it does.
#[test]
fn an_open_crash_report_scrolls_inside_the_view_without_moving_it() {
    let ui = window();
    server_logs(&ui);
    set_view(&ui, |view| {
        view.files = ModelRc::new(VecModel::from(vec![log_file()]));
        view.mode = "crashes".into();
    });
    settle(&ui);
    let closed = file_list_top(&ui);

    set_view(&ui, |view| {
        view.file = "2026-08-30-1.log.gz".into();
        view.report = "    at net.minecraft.server.Main.main(Main.java:125)\n"
            .repeat(400)
            .into();
    });
    settle(&ui);
    let open = file_list_top(&ui);
    assert!(
        (closed - open).abs() < 1.0,
        "the file list starts at {closed}px, and at {open}px once a report is open"
    );
    let copy = ElementHandle::find_by_accessible_label(&ui, &lookup("gui-copy"))
        .find(|element| element.size().width > 0.0)
        .expect("the open report can be copied");
    let bottom = copy.absolute_position().y + copy.size().height;
    let list = ElementHandle::find_by_element_type_name(&ui, "DiagnosticFileList")
        .find(|list| list.size().width > 0.0)
        .expect("the file list");
    let list_bottom = list.absolute_position().y + list.size().height;
    assert!(
        (bottom - list_bottom).abs() < 1.0,
        "the report ends at {bottom}px and the file list at {list_bottom}px"
    );
}

/// Where the file list of whichever sub-tab is open begins.
fn file_list_top(ui: &AppWindow) -> f32 {
    ElementHandle::find_by_element_type_name(ui, "DiagnosticFileList")
        .find(|list| list.size().width > 0.0)
        .expect("the open sub-tab lists its files")
        .absolute_position()
        .y
}

fn server_logs(ui: &AppWindow) {
    support::show_server(ui, server(), "Logs");
    set_view(ui, |view| view.mode = "live".into());
}

fn chunks(count: usize) -> ModelRc<LogChunk> {
    ModelRc::new(VecModel::from(
        (0..count)
            .map(|index| LogChunk {
                text: format!("[12:00:{index:02}] [Server thread/INFO]: line {index}").into(),
                level: "info".into(),
            })
            .collect::<Vec<_>>(),
    ))
}

/// Lines far wider than the window, so wrapping has something to do.
fn long_chunks(count: usize) -> ModelRc<LogChunk> {
    ModelRc::new(VecModel::from(
        (0..count)
            .map(|index| LogChunk {
                text: format!(
                    "[12:00:{index:02}] [Server thread/INFO]: {}",
                    "entity data goes on and on ".repeat(20)
                )
                .into(),
                level: "info".into(),
            })
            .collect::<Vec<_>>(),
    ))
}

/// One unwrapped row's height, measured from the view itself rather than
/// assumed, because it follows the bundled monospace family.
fn one_line_height(ui: &AppWindow) -> f32 {
    set_view(ui, |view| view.wrap_lines = false);
    settle(ui);
    let height = console_rows(ui)
        .first()
        .map_or(0.0, |row| row.size().height);
    set_view(ui, |view| view.wrap_lines = true);
    settle(ui);
    height
}

fn log_file() -> DiagnosticRow {
    DiagnosticRow {
        scope_kind: "server".into(),
        scope_id: "repro-server".into(),
        entity: "Repro Server".into(),
        kind: "log".into(),
        name: "2026-08-30-1.log.gz".into(),
        path: "/tmp/ephervex/servers/repro-server/server/logs/2026-08-30-1.log.gz".into(),
        modified: "Yesterday".into(),
        size: "18 KiB".into(),
        summary: SharedString::default(),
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

fn client() -> InstanceRow {
    InstanceRow {
        id: "repro-client".into(),
        name: "Repro Client".into(),
        ..InstanceRow::default()
    }
}

fn server() -> ServerRow {
    ServerRow {
        snapshot_deletion_note: "Deleting files also deletes 2 retained snapshots.".into(),
        id: "repro-server".into(),
        name: "Repro Server".into(),
        minecraft: "1.21.1".into(),
        loader: "NeoForge 21.1.249".into(),
        loader_kind: "neoforge".into(),
        storage: "Temporary".into(),
        storage_kind: "temporary".into(),
        relationship: "Standalone".into(),
        linked_client_id: SharedString::default(),
        state: "Stopped".into(),
        state_kind: "stopped".into(),
        state_detail: "Not running".into(),
        address: "127.0.0.1:25565".into(),
        restart_required: false,
        path: "/tmp/ephervex/servers/repro-server".into(),
        installed: true,
        can_start: true,
        can_stop: false,
        can_restart: false,
        can_kill: false,
        can_send_command: false,
        console_status: SharedString::default(),
        console_completion: 0,
        console_delivered: false,
        can_connect: false,
        connect_reason: SharedString::default(),
        restart_stage: SharedString::default(),
        needs_attention: false,
        paired_client_id: SharedString::default(),
        paired_client_name: SharedString::default(),
        pair_start_together: false,
        pair_starting: false,
        favorite: false,
        icon_slot: -1,
        problems: 0,
        state_line: "".into(),
        last_run: "".into(),
        open: false,
    }
}

/// A pane too narrow for the toolbar's controls keeps them whole and apart,
/// reachable by scrolling the row, rather than squeezing them over one another.
#[test]
fn a_narrow_pane_keeps_the_log_toolbar_controls_apart() {
    let ui = window();
    ui.window().set_size(PhysicalSize::new(1120, 900));
    server_logs(&ui);
    set_view(&ui, |view| {
        view.chunks = chunks(5);
        view.has_content = true;
    });
    settle(&ui);

    let place = |key: &str| {
        let element = ElementHandle::find_by_accessible_label(&ui, &lookup(key))
            .find(|element| element.size().width > 0.0)
            .expect("the toolbar control is shown");
        let left = element.absolute_position().x;
        (left, left + element.size().width)
    };
    let selection = place("gui-copy-selection");
    let whole = place("gui-copy-whole-log");
    assert!(
        selection.1 <= whole.0 + 0.5,
        "Copy selection ends at {}, Copy whole log starts at {}",
        selection.1,
        whole.0
    );
}
