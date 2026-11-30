//! Confirmations and prompts that start from an instance card or an `ephervex://` link.

use ephervex_gui::ui::{AppWindow, InstanceRow, PromoteServerRow};
use slint::{Model, SharedString};

use super::rows;

pub(crate) fn instances_page(ui: &AppWindow) {
    ui.set_workspace_open(false);
    ui.set_settings_open(false);
    ui.set_modal_error(SharedString::default());
}

fn client(ui: &AppWindow) -> InstanceRow {
    ui.get_instances().row_data(0).unwrap_or_default()
}

/// The host list naming an instance it leaves out because a newer Ephervex
/// saved a value this version does not know. The list is shortened so the note
/// below the cards is in view.
pub(crate) fn instances_unreadable_entry(ui: &AppWindow) {
    instances_page(ui);
    let shown = super::instance_rows()
        .into_iter()
        .take(3)
        .collect::<Vec<_>>();
    ui.set_instance_total(i32::try_from(shown.len()).unwrap_or(i32::MAX));
    ui.set_instances(rows(shown));
    let name = [("name", ephervex_i18n::Arg::from("Quilt Sandbox"))];
    let mut note =
        ephervex_i18n::lookup_args("error-registry-index-row-written-by-newer", name.clone());
    if let Some(action) = ephervex_i18n::lookup_attribute_args(
        "error-registry-index-row-written-by-newer",
        "action",
        name,
    ) {
        note = format!("{note} {action}");
    }
    ui.set_unreadable_instances(rows(vec![SharedString::from(note)]));
}

/// Moving a temporary instance to persistent storage, with its linked server offered.
pub(crate) fn instance_make_persistent_dialog(ui: &AppWindow) {
    instances_page(ui);
    let client = client(ui);
    ui.set_pending_action_id(client.id);
    ui.set_promote_instance_name(client.name);
    ui.set_promote_destination("/demo/ephervex/instances/cavestone".into());
    ui.set_promote_servers(rows(vec![PromoteServerRow {
        id: "cavestone-server".into(),
        display: "CaveStone Server".into(),
        selected: true,
    }]));
    ui.set_modal("make-persistent".into());
}

/// Removing an instance that has a running linked server.
pub(crate) fn instance_delete_confirmation(ui: &AppWindow) {
    instances_page(ui);
    let client = client(ui);
    ui.set_pending_action_id(client.id);
    ui.set_pending_action_name(client.name);
    ui.set_pending_action_linked_servers(1);
    ui.set_pending_action_stoppable_linked_servers(1);
    ui.set_pending_action_unstoppable_linked_servers(0);
    ui.set_pending_snapshot_deletion_note(
        ephervex_i18n::lookup_args(
            "gui-delete-host-snapshots",
            [("count", ephervex_i18n::Arg::Count(4))],
        )
        .into(),
    );
    ui.set_modal("delete-instance".into());
}

/// Copying a persistent instance that records two mods with no jar in its mods folder.
pub(crate) fn instance_duplicate_dialog(ui: &AppWindow) {
    instances_page(ui);
    ui.set_pending_action_id(client(ui).id);
    ui.set_duplicate_source_persistent(true);
    ui.set_duplicate_persistent(false);
    ui.set_absent_mods(rows(["Corpse", "Lootr"].map(SharedString::from).to_vec()));
    ui.set_modal("duplicate-instance".into());
}

/// Choosing another build of the same loader for a pack instance.
pub(crate) fn instance_change_loader_dialog(ui: &AppWindow) {
    instances_page(ui);
    ui.set_pending_action_id(client(ui).id);
    ui.set_loader_change_current("47.4.10".into());
    ui.set_loader_change_versions(rows(
        ["47.4.10", "47.4.9", "47.4.8", "47.3.12", "47.2.20"]
            .map(SharedString::from)
            .to_vec(),
    ));
    ui.set_loader_change_selected("47.4.9".into());
    ui.set_loader_change_loading(false);
    ui.set_loader_change_unverifiable(2);
    ui.set_modal("loader-change".into());
}

/// The same dialog after the selected build was refused over mods whose catalog
/// does not list them for the instance's loader, offering Install Anyway.
pub(crate) fn instance_change_loader_refused(ui: &AppWindow) {
    instance_change_loader_dialog(ui);
    ui.set_loader_change_unverifiable(0);
    let refused = |name: &str| -> SharedString {
        ephervex_i18n::lookup_args(
            "gui-loader-change-blocked-mod",
            [
                ("name", ephervex_i18n::Arg::from(name)),
                (
                    "reasons",
                    ephervex_i18n::Arg::from(ephervex_i18n::lookup_args(
                        "mod-incompatible-loader",
                        [("required", ephervex_i18n::Arg::from("Forge"))],
                    )),
                ),
            ],
        )
        .into()
    };
    ui.set_loader_change_blocked(rows(vec![refused("AIOT Botania"), refused("Extra Disks")]));
}

/// The approval asked for before a link downloads from a host not yet trusted.
pub(crate) fn import_link_trust_prompt(ui: &AppWindow) {
    instances_page(ui);
    let link =
        "https://cdn.modrinth.com/data/3HsvIkiC/versions/sH76UFa2/CaveStone-1.1.0-modrinth.mrpack";
    ui.set_pack_link_url(link.into());
    ui.set_pack_link_display(link.into());
    ui.set_pack_link_host("cdn.modrinth.com".into());
    ui.set_pack_link_redirected(false);
    ui.set_pack_link_remember(false);
    ui.set_pack_link_downloading(false);
    ui.set_modal("open-pack-link".into());
}

/// A client's Run card with the account choice for one launch.
pub(crate) fn account_launch_picker(ui: &AppWindow) {
    super::client_hosts::client_overview(ui);
}
