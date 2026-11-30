//! Work under way: imports, launches, running servers, and the Activity and Running pages.

use ephervex_gui::ui::{
    ActivityRow, AppWindow, HostView, InstanceRow, PendingEntityRow, RunningRow, WorkspacePaneRow,
    WorkspaceSurfaceRow,
};
use ephervex_gui::workspace_layout::Surface;
use ephervex_i18n::{Arg, lookup, lookup_args, lookup_attribute};
use slint::SharedString;

use super::{instance_rows, rows, server_rows};

/// The instance the running import creates, which its card opens.
const IMPORTING_INSTANCE_ID: &str = "cavestone-import";

const IMPORT_FILES_DONE: i64 = 31;
const IMPORT_FILES_TOTAL: i64 = 54;

/// The line under an operation title, composed as the Activity page composes it.
fn stage_detail(stage: &str, current: i64, total: i64) -> String {
    let count = lookup_args(
        "gui-operation-item-count",
        [
            ("current", Arg::Count(current)),
            ("total", Arg::Count(total)),
        ],
    );
    format!("{} | {count}", lookup(stage))
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn import_progress() -> f32 {
    (IMPORT_FILES_DONE as f64 / IMPORT_FILES_TOTAL as f64) as f32
}

/// Moves the row with this id to the front so the list shows it without scrolling.
fn bring_to_front<T>(mut items: Vec<T>, is_target: impl Fn(&T) -> bool) -> Vec<T> {
    if let Some(position) = items.iter().position(is_target) {
        let item = items.remove(position);
        items.insert(0, item);
    }
    items
}

fn import_pending_row() -> PendingEntityRow {
    PendingEntityRow {
        id: "creation-1".into(),
        name: "CaveStone-1.1.0-modrinth.mrpack".into(),
        target: lookup("gui-import-modpack").into(),
        loader_kind: "vanilla".into(),
        storage: lookup("gui-temporary").into(),
        storage_kind: "temporary".into(),
        state: lookup("gui-state-creating").into(),
        instance_id: IMPORTING_INSTANCE_ID.into(),
        detail: stage_detail(
            "operation-stage-downloading-files",
            IMPORT_FILES_DONE,
            IMPORT_FILES_TOTAL,
        )
        .into(),
        progress: import_progress(),
        ..PendingEntityRow::default()
    }
}

pub(crate) fn import_modpack_running(ui: &AppWindow) {
    ui.set_workspace_open(false);
    ui.set_settings_open(false);
    ui.set_pending_instances(rows(vec![import_pending_row()]));
}

/// The Overview of the instance a running import creates, opened from its card.
pub(crate) fn importing_instance(ui: &AppWindow) {
    ui.set_pending_instances(rows(vec![import_pending_row()]));
    let pack = instance_rows()
        .into_iter()
        .find(|row| row.id == "cavestone")
        .unwrap_or_default();
    let client = InstanceRow {
        id: IMPORTING_INSTANCE_ID.into(),
        name: "CaveStone 1.1.0".into(),
        minecraft: pack.minecraft,
        loader: pack.loader,
        loader_kind: pack.loader_kind,
        storage: lookup("gui-temporary").into(),
        storage_kind: "temporary".into(),
        mods: i32::try_from(IMPORT_FILES_TOTAL).unwrap_or(i32::MAX),
        state: lookup("gui-state-importing").into(),
        state_kind: "importing".into(),
        group_index: -1,
        icon_slot: -1,
        ..InstanceRow::default()
    };
    let surfaces = Surface::client()
        .iter()
        .map(|surface| WorkspaceSurfaceRow {
            id: surface.id().into(),
            label: lookup(surface.label()).into(),
        })
        .collect::<Vec<_>>();
    ui.set_host_views(rows(vec![HostView {
        kind: "client".into(),
        id: client.id.clone(),
        importing: true,
        client,
        surfaces: rows(surfaces),
        ..HostView::default()
    }]));
    ui.set_workspace_panes(rows(vec![WorkspacePaneRow {
        id: 1,
        host: 0,
        log: -1,
        surface: "Overview".into(),
        label: "CaveStone 1.1.0, Overview".into(),
        can_split_beside: true,
        ..WorkspacePaneRow::default()
    }]));
    ui.set_workspace_back_label(lookup("gui-instances").into());
    ui.set_settings_open(false);
    ui.set_workspace_open(true);
}

pub(crate) fn activity_import_in_progress(ui: &AppWindow) {
    let failure = {
        let message = lookup("error-pack-manifest-invalid");
        match lookup_attribute("error-pack-manifest-invalid", "action") {
            Some(action) => format!("{message}\n{action}"),
            None => message,
        }
    };
    let activity =
        |id: &str, title: &str, entity: &str, status: &str, detail: String, time: &str| {
            ActivityRow {
                id: id.into(),
                title: lookup(title).into(),
                entity: entity.into(),
                status: lookup(status).into(),
                detail: detail.into(),
                time: time.into(),
                indeterminate: true,
                ..ActivityRow::default()
            }
        };
    ui.set_activities(rows(vec![
        ActivityRow {
            progress: import_progress(),
            indeterminate: false,
            active: true,
            cancellable: true,
            ..activity(
                "operation-14",
                "operation-importing-pack",
                "CaveStone",
                "gui-state-running",
                stage_detail(
                    "operation-stage-downloading-files",
                    IMPORT_FILES_DONE,
                    IMPORT_FILES_TOTAL,
                ),
                "14:32:08",
            )
        },
        ActivityRow {
            active: true,
            cancellable: true,
            ..activity(
                "operation-15",
                "operation-installing-mods",
                "Utility Mods",
                "gui-state-queued",
                String::new(),
                "14:32:11",
            )
        },
        ActivityRow {
            indeterminate: false,
            progress: 1.0,
            ..activity(
                "operation-13",
                "operation-creating-instance",
                "Vanilla Test",
                "gui-state-completed",
                lookup("operation-stage-publishing"),
                "14:29:46",
            )
        },
        ActivityRow {
            failed: true,
            ..activity(
                "operation-12",
                "operation-importing-pack",
                "Create+",
                "gui-state-failed",
                failure,
                "14:21:03",
            )
        },
        activity(
            "operation-11",
            "operation-creating-snapshot",
            "CaveStone",
            "gui-state-canceled",
            String::new(),
            "14:17:52",
        ),
    ]));
    ui.set_workspace_open(false);
    ui.set_settings_open(false);
}

pub(crate) fn instance_launching(ui: &AppWindow) {
    let launching = bring_to_front(instance_rows(), |row| row.state_kind == "starting");
    ui.set_instances(rows(launching));
    ui.set_workspace_open(false);
    ui.set_settings_open(false);
}

fn servers_page_with(ui: &AppWindow, state_kind: &str) {
    let servers = bring_to_front(server_rows(), |row| row.state_kind == state_kind);
    let shown = servers.first().map(|row| row.id.clone());
    ui.set_listed_servers(rows(servers));
    if let Some(id) = shown {
        ui.set_reveal_host_id(id);
        ui.set_reveal_token(1);
    }
    ui.set_workspace_open(false);
    ui.set_settings_open(false);
}

pub(crate) fn server_starting(ui: &AppWindow) {
    servers_page_with(ui, "starting");
}

pub(crate) fn server_running(ui: &AppWindow) {
    servers_page_with(ui, "running");
}

fn uptime_minutes(minutes: i64) -> SharedString {
    lookup_args("gui-uptime-minutes", [("count", Arg::Count(minutes))]).into()
}

fn usage(cpu: &str, memory: &str) -> SharedString {
    lookup_args(
        "gui-process-usage",
        [("cpu", Arg::from(cpu)), ("memory", Arg::from(memory))],
    )
    .into()
}

pub(crate) fn running_page(ui: &AppWindow) {
    ui.set_running(rows(vec![
        RunningRow {
            kind: "client".into(),
            id: "photon".into(),
            name: "Photon".into(),
            pid: "48213".into(),
            uptime: uptime_minutes(12),
            usage: usage("214", "6.1 GiB"),
            last_line: "[14Oct2026 19:24:54.763] [Render thread/INFO] [mezz.jei.core.util.LoggedTimer/]: Starting JEI took 3.518 s".into(),
            can_stop: true,
            icon_slot: -1,
            ..RunningRow::default()
        },
        RunningRow {
            kind: "server".into(),
            id: "photon-server".into(),
            name: "Photon Server".into(),
            pid: "48999".into(),
            uptime: lookup_args(
                "gui-uptime-hours",
                [("hours", Arg::from(2)), ("minutes", Arg::from(1))],
            )
            .into(),
            usage: usage("61", "2.4 GiB"),
            last_line: "[14Oct2026 19:18:14.960] [Server thread/INFO] [net.minecraft.server.dedicated.DedicatedServer/]: Done (7.039s)! For help, type \"help\""
                .into(),
            controllable: true,
            can_stop: true,
            icon_slot: -1,
            ..RunningRow::default()
        },
    ]));
    ui.set_workspace_open(false);
    ui.set_settings_open(false);
}
