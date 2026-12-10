//! The Home page: what is running, what needs attention, the hosts to continue
//! with, recent activity, and the right column's counts and cache meter.

use ephervex_gui::ui::{AppWindow, AttentionRow, InstanceRow, ResumeRow, ServerRow};
use ephervex_i18n::{Arg, lookup, lookup_args, lookup_attribute_args};
use slint::Model;

use super::{in_progress, rows};

/// The greeting Home shows for an afternoon, named for the default account.
fn greeting(name: &str) -> String {
    lookup_attribute_args(
        "gui-home-greeting-afternoon",
        "named",
        [("name", Arg::from(name))],
    )
    .unwrap_or_else(|| lookup("gui-home-greeting-afternoon"))
}

fn resume_client(row: &InstanceRow) -> ResumeRow {
    ResumeRow {
        kind: "client".into(),
        id: row.id.clone(),
        host_name: row.name.clone(),
        last_run: row.last_run.clone(),
        state_line: row.state_line.clone(),
        minecraft: row.minecraft.clone(),
        loader: row.loader.clone(),
        loader_kind: row.loader_kind.clone(),
        state_kind: row.state_kind.clone(),
        needs_attention: row.needs_attention,
        can_launch: row.can_launch,
        launching: row.launching,
    }
}

fn resume_server(row: &ServerRow) -> ResumeRow {
    ResumeRow {
        kind: "server".into(),
        id: row.id.clone(),
        host_name: row.name.clone(),
        last_run: row.last_run.clone(),
        state_line: row.state_line.clone(),
        minecraft: row.minecraft.clone(),
        loader: row.loader.clone(),
        loader_kind: row.loader_kind.clone(),
        state_kind: row.state_kind.clone(),
        needs_attention: row.needs_attention,
        can_launch: row.can_start,
        launching: false,
    }
}

/// The Home data every capture carries: the greeting, the counts beside the
/// list, the hosts to continue with, and the shared cache meter. What is
/// running, what needs attention, and activity are left to the states that
/// show them.
pub(crate) fn install_home_base(ui: &AppWindow, instances: &[InstanceRow], servers: &[ServerRow]) {
    ui.set_home_greeting(greeting("MelanX").into());
    let count = |kind: &str| {
        i32::try_from(
            instances
                .iter()
                .filter(|row| row.storage_kind == kind)
                .count(),
        )
        .unwrap_or(i32::MAX)
    };
    ui.set_home_temporary_count(count("temporary"));
    ui.set_home_persistent_count(count("persistent"));
    ui.set_home_server_count(i32::try_from(servers.len()).unwrap_or(i32::MAX));
    let mut resume: Vec<ResumeRow> = instances
        .iter()
        .filter(|row| row.state_kind == "ready" && !row.needs_attention)
        .take(3)
        .map(resume_client)
        .collect();
    resume.extend(
        servers
            .iter()
            .filter(|row| row.state_kind == "stopped")
            .take(1)
            .map(resume_server),
    );
    ui.set_home_resume(rows(resume));
    ui.set_artifact_cache_usage_known(true);
    ui.set_artifact_cache_used("4.2 GiB".into());
    ui.set_artifact_cache_total("20 GiB".into());
    ui.set_artifact_cache_fill(0.21);
}

/// The instance that needs a fix.
const FOG_HOST: &str = "the horrors in the fog";

/// The line under an attention title: the host's target, as the launcher words it.
fn target(minecraft: &str, loader: &str) -> String {
    lookup_args(
        "gui-target-summary",
        [
            ("first", Arg::from(minecraft)),
            ("second", Arg::from(loader)),
        ],
    )
}

/// The row for the instance whose folder is missing, a problem that stops a start.
fn fog_attention(ui: &AppWindow) -> AttentionRow {
    let detail = ui
        .get_instances()
        .iter()
        .find(|row| row.name == FOG_HOST)
        .map(|row| target(&row.minecraft, &row.loader))
        .unwrap_or_default();
    AttentionRow {
        kind: "client".into(),
        id: "fog".into(),
        host_name: FOG_HOST.into(),
        title: lookup("gui-attention-missing-root").into(),
        detail: detail.into(),
        surface: "Overview".into(),
    }
}

/// "2 running | 1 problem", with each count Home shows.
fn summary(parts: &[(&str, i64)]) -> String {
    parts
        .iter()
        .map(|(key, count)| lookup_args(key, [("count", Arg::Count(*count))]))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Home with running hosts, a host that needs a fix, and an import under way.
pub(crate) fn home_page(ui: &AppWindow) {
    in_progress::running_page(ui);
    in_progress::activity_import_in_progress(ui);
    ui.set_home_summary(
        summary(&[
            ("gui-home-summary-running", 2),
            ("gui-home-summary-problems", 1),
        ])
        .into(),
    );
    ui.set_home_attention(rows(vec![fog_attention(ui)]));
}

/// Home listing a problem that stops a start beside a warning a server starts
/// with, counted separately.
pub(crate) fn home_warning(ui: &AppWindow) {
    home_page(ui);
    ui.set_home_summary(
        summary(&[
            ("gui-home-summary-running", 2),
            ("gui-home-summary-problems", 1),
            ("gui-home-summary-warnings", 1),
        ])
        .into(),
    );
    let server = ui
        .get_listed_servers()
        .iter()
        .find(|row| row.id == "cavestone-server")
        .unwrap_or_default();
    ui.set_home_attention(rows(vec![
        fog_attention(ui),
        AttentionRow {
            kind: "server".into(),
            id: server.id.clone(),
            host_name: server.name.clone(),
            title: lookup("gui-attention-best-effort-server-conversion").into(),
            detail: target(&server.minecraft, &server.loader).into(),
            surface: "Overview".into(),
        },
    ]));
}
