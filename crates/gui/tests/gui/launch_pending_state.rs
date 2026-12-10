//! A Launch that was pressed and has not started the game: every control that
//! offers a launch of the instance waits, says why on hover, and the status
//! reads as the start it is.

use crate::support;

use ephervex_gui::ui::{AppWindow, InstanceRow, ResumeRow};
use ephervex_i18n::{Arg, lookup, lookup_args};
use i_slint_backend_testing::ElementHandle;
use slint::{ComponentHandle, ModelRc, VecModel};

fn settle(ui: &AppWindow) {
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render");
}

fn button(ui: &AppWindow, message: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, &lookup(message))
        .filter(|element| element.accessible_enabled().is_some())
        .max_by(|left, right| left.size().width.total_cmp(&right.size().width))
        .expect("the page offers the button")
}

fn shown(ui: &AppWindow, label: &str) -> bool {
    ElementHandle::find_by_accessible_label(ui, label).any(|element| element.size().width > 0.0)
}

fn client(launching: bool) -> InstanceRow {
    InstanceRow {
        id: "host".into(),
        name: "Repro Client".into(),
        state: "Ready".into(),
        state_kind: "ready".into(),
        can_launch: true,
        launching,
        ..InstanceRow::default()
    }
}

fn workspace(row: InstanceRow) -> AppWindow {
    let ui = support::test_window();
    support::show_client(&ui, row, "Overview");
    settle(&ui);
    ui
}

#[test]
fn a_pending_launch_reads_launching_and_waits_with_a_reason() {
    let ui = workspace(client(true));

    assert!(
        !shown(&ui, &lookup("gui-launch")),
        "no button still says Launch"
    );
    let launching = button(&ui, "gui-launching");
    assert_eq!(launching.accessible_enabled(), Some(false));
    assert_eq!(
        launching.accessible_description().as_deref(),
        Some(lookup("gui-hint-launch-pending").as_str())
    );
    let launch_as = button(&ui, "gui-launch-as");
    assert_eq!(launch_as.accessible_enabled(), Some(false));
    assert_eq!(
        launch_as.accessible_description().as_deref(),
        Some(lookup("gui-hint-launch-pending").as_str())
    );
    assert!(
        shown(&ui, &lookup("gui-state-starting")),
        "the status says the instance is starting"
    );
}

#[test]
fn a_launch_that_settled_offers_launch_again() {
    let ui = workspace(client(true));
    support::update_host(&ui, 0, |view| view.client.launching = false);
    settle(&ui);

    assert!(!shown(&ui, &lookup("gui-launching")));
    assert_eq!(button(&ui, "gui-launch").accessible_enabled(), Some(true));
    assert_eq!(
        button(&ui, "gui-launch-as").accessible_enabled(),
        Some(true)
    );
}

#[test]
fn a_running_game_is_stopped_not_waited_for_even_before_the_launch_settles() {
    let mut row = client(true);
    row.can_launch = false;
    row.can_kill = true;
    row.state = "Running".into();
    row.state_kind = "running".into();
    let ui = workspace(row);

    assert!(!shown(&ui, &lookup("gui-launching")));
    assert_eq!(
        button(&ui, "gui-stop-game").accessible_enabled(),
        Some(true)
    );
}

#[test]
fn home_waits_on_a_host_to_continue_whose_launch_is_pending() {
    let ui = support::test_window();
    support::open_home(&ui);
    let resume = |launching| ResumeRow {
        kind: "client".into(),
        id: "c1".into(),
        host_name: "Train schedule".into(),
        last_run: "yesterday".into(),
        state_line: "Last run yesterday".into(),
        minecraft: "1.20.1".into(),
        loader: "Forge 47.2.0".into(),
        loader_kind: "forge".into(),
        state_kind: "ready".into(),
        needs_attention: false,
        can_launch: true,
        launching,
    };
    let launch = || {
        ElementHandle::find_by_accessible_label(
            &ui,
            &lookup_args(
                "gui-home-launch-host",
                [("value", Arg::from("Train schedule".to_owned()))],
            ),
        )
        .find(|element| element.size().width > 0.0)
        .expect("the card offers Launch")
    };

    ui.set_home_resume(ModelRc::new(VecModel::from(vec![resume(false)])));
    settle(&ui);
    assert_eq!(launch().accessible_enabled(), Some(true));

    ui.set_home_resume(ModelRc::new(VecModel::from(vec![resume(true)])));
    settle(&ui);
    assert_eq!(launch().accessible_enabled(), Some(false));
    assert_eq!(
        launch().accessible_description().as_deref(),
        Some(lookup("gui-hint-launch-pending").as_str())
    );
}
