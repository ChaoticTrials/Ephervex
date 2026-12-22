//! A highlighted row never paints over the rounded outline of the card that
//! holds it.
//!
//! Lists clip their rows square inside the outline, so a row that fills itself
//! has to follow the card's inner curve on its own, and a scrolling list has to
//! stay clear of the outline at both ends.

// Pixel coordinates are small and never negative.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use crate::support;

use std::rc::Rc;

use ephervex_gui::ui::{
    AppWindow, GuiI18n, InstanceRow, LicenseRow, LogView, ModRow, ServerRow, Theme,
};
use ephervex_i18n::{Arg, lookup, lookup_args};
use i_slint_backend_testing::{ElementHandle, TestingBackend, TestingBackendOptions};
use slint::{
    ComponentHandle, Image, ModelRc, PhysicalSize, Rgba8Pixel, SharedPixelBuffer, SharedString,
    VecModel,
};

/// A window tall enough that a few rows fit without scrolling.
const TALL: (u32, u32) = (1480, 900);
/// A window in which a long list has to scroll.
const SHORT: (u32, u32) = (1480, 500);

#[test]
fn tinted_first_and_last_rows_leave_the_outline_intact() {
    let ui = window(TALL);
    for scale in [1.0, 1.25] {
        ui.global::<Theme>().set_text_scale(scale);
        show(&ui, 3, "");
        let plain = snapshot(&ui);
        show(&ui, 3, "high");
        let tinted = snapshot(&ui);

        assert_outline_unchanged(&ui, &plain, &tinted);
    }
}

#[test]
fn a_tinted_list_scrolled_between_rows_leaves_the_outline_intact() {
    let ui = window(SHORT);
    show(&ui, 40, "");
    scroll(&ui, 150.0);
    let plain = snapshot(&ui);
    show(&ui, 40, "high");
    scroll(&ui, 150.0);
    let tinted = snapshot(&ui);

    assert_outline_unchanged(&ui, &plain, &tinted);
}

#[test]
fn a_hovered_license_row_leaves_the_outline_intact() {
    let ui = window((1500, 1200));
    support::open_settings(&ui, "About & Licenses");
    let rows: Vec<LicenseRow> = (0..3)
        .map(|index| LicenseRow {
            name: format!("package-{index}").into(),
            version: "1.0.0".into(),
            license: "MIT".into(),
            ..LicenseRow::default()
        })
        .collect();
    ui.set_third_party_packages(ModelRc::from(Rc::new(VecModel::from(rows))));
    let plain = snapshot(&ui);
    let row = ElementHandle::find_by_accessible_label(&ui, "package-0 1.0.0")
        .find(|element| element.size().width > 0.0)
        .expect("the first package is listed");
    let origin = row.absolute_position();
    let size = row.size();
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(
                origin.x + size.width / 2.0,
                origin.y + size.height / 2.0,
            ),
        });
    let hovered = snapshot(&ui);

    let theme = ui.global::<Theme>();
    let border = theme.get_strong_border_width();
    let probe = (
        (origin.x + 4.0 * theme.get_card_radius()) as usize,
        (origin.y + 4.0) as usize,
    );
    assert_ne!(pixel(&plain, probe), pixel(&hovered, probe));
    // The list starts at the group's inside, one outline below its top.
    let card = Card {
        x: origin.x - border,
        y: origin.y - border,
        width: size.width + 2.0 * border,
    };
    let changed = changed_outline_pixels(&ui, &plain, &hovered, &card, false);
    assert!(
        changed.is_empty(),
        "the hover reaches the outline: {changed:?}"
    );
}

#[test]
fn an_open_crash_report_leaves_the_outline_intact() {
    let ui = window(TALL);
    let server = ServerRow {
        id: "an-id".into(),
        ..ServerRow::default()
    };
    support::show_server(&ui, server, "Logs");
    let mut view = LogView {
        mode: "crashes".into(),
        ..LogView::default()
    };
    ui.set_log_views(ModelRc::new(VecModel::from(vec![view.clone()])));
    let empty = snapshot(&ui);
    view.report = "    at net.minecraft.server.Main.main(Main.java:125)\n"
        .repeat(100)
        .into();
    ui.set_log_views(ModelRc::new(VecModel::from(vec![view])));
    let open = snapshot(&ui);

    let list = ElementHandle::find_by_element_type_name(&ui, "DiagnosticFileList")
        .find(|element| element.size().width > 0.0)
        .expect("the file list");
    // The Copy button spans the report's card.
    let copy = ElementHandle::find_by_accessible_label(&ui, &lookup("gui-copy"))
        .find(|element| element.size().width > 0.0)
        .expect("the open report can be copied");
    let card = Card {
        x: copy.absolute_position().x,
        y: list.absolute_position().y,
        width: copy.size().width,
    };
    let changed = changed_outline_pixels(&ui, &empty, &open, &card, false);
    assert!(
        changed.is_empty(),
        "the report reaches the outline: {changed:?}"
    );
}

/// One end of a card: its left edge, that end's edge, and its width.
struct Card {
    x: f32,
    y: f32,
    width: f32,
}

/// The pixels on or outside the outline, in the two corners of one end of the
/// card, that differ between the two renders.
fn changed_outline_pixels(
    ui: &AppWindow,
    plain: &SharedPixelBuffer<Rgba8Pixel>,
    other: &SharedPixelBuffer<Rgba8Pixel>,
    card: &Card,
    bottom: bool,
) -> Vec<(bool, usize, usize)> {
    let theme = ui.global::<Theme>();
    let radius = theme.get_card_radius();
    let inner = radius - theme.get_strong_border_width();
    let mut changed = Vec::new();
    for right in [false, true] {
        for dy in 0..radius as usize {
            for dx in 0..radius as usize {
                // Pixel centers, measured from the corner's arc center.
                let from_center = (radius - dx as f32 - 0.5).hypot(radius - dy as f32 - 0.5);
                // Half a pixel of the edge antialiases against the fill.
                if from_center < inner + 0.75 {
                    continue;
                }
                let x = if right {
                    (card.x + card.width).round() as usize - 1 - dx
                } else {
                    card.x.round() as usize + dx
                };
                let y = if bottom {
                    card.y.round() as usize - 1 - dy
                } else {
                    card.y.round() as usize + dy
                };
                if pixel(plain, (x, y)) != pixel(other, (x, y)) {
                    changed.push((right, dx, dy));
                }
            }
        }
    }
    changed
}

/// Compares, at each corner of the list card, every pixel on or outside the
/// outline. Only the card's inside may change with the rows' tint.
fn assert_outline_unchanged(
    ui: &AppWindow,
    plain: &SharedPixelBuffer<Rgba8Pixel>,
    tinted: &SharedPixelBuffer<Rgba8Pixel>,
) {
    let card = ElementHandle::find_by_element_id(ui, "ManagedModsPanel::mod-card")
        .find(|element| element.size().width > 0.0)
        .expect("the card is on screen");
    let origin = card.absolute_position();
    let size = card.size();
    let theme = ui.global::<Theme>();

    // The rows really are tinted, or an unchanged corner would prove nothing.
    let middle = (
        (origin.x + size.width / 2.0) as usize,
        (origin.y + theme.get_mod_row_height() / 2.0) as usize,
    );
    assert_ne!(pixel(plain, middle), pixel(tinted, middle));

    let top = Card {
        x: origin.x,
        y: origin.y,
        width: size.width,
    };
    // For the bottom end, `y` is the card's lower edge.
    let lower = Card {
        y: origin.y + size.height,
        ..top
    };
    let changed = changed_outline_pixels(ui, plain, tinted, &top, false);
    assert!(
        changed.is_empty(),
        "the tint reaches the top outline: {changed:?}"
    );
    let changed = changed_outline_pixels(ui, plain, tinted, &lower, true);
    assert!(
        changed.is_empty(),
        "the tint reaches the bottom outline: {changed:?}"
    );
}

fn pixel(image: &SharedPixelBuffer<Rgba8Pixel>, (x, y): (usize, usize)) -> [u8; 3] {
    let at = image.as_slice()[y * image.width() as usize + x];
    [at.r, at.g, at.b]
}

fn snapshot(ui: &AppWindow) -> SharedPixelBuffer<Rgba8Pixel> {
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render")
}

/// Scrolls the list down by `by` logical pixels with the wheel.
fn scroll(ui: &AppWindow, by: f32) {
    snapshot(ui);
    let card = ElementHandle::find_by_element_id(ui, "ManagedModsPanel::mod-card")
        .find(|element| element.size().width > 0.0)
        .expect("the card is on screen");
    let origin = card.absolute_position();
    let size = card.size();
    let position =
        slint::LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y: -by,
        });
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerExited);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
    snapshot(ui);
}

fn mod_row(index: usize, suspect: &str) -> ModRow {
    let title = format!("Mod {index}");
    ModRow {
        project_id: title.clone().into(),
        logical_path: format!("mods/mod-{index}.jar").into(),
        title: title.into(),
        file_name: format!("mod-{index}.jar").into(),
        version: "1.0.0".into(),
        version_known: true,
        provider: "CurseForge".into(),
        provider_kind: "curseforge".into(),
        origin: "Added".into(),
        origin_kind: "user_selected".into(),
        compatibility: SharedString::default(),
        author: SharedString::default(),
        icon: Image::default(),
        enabled: true,
        deleted: false,
        pack_owned: false,
        can_manage: true,
        can_change_version: false,
        can_update: false,
        can_remove: true,
        can_delete_file: true,
        restriction: SharedString::default(),
        suspect_reason: SharedString::default(),
        suspect_confidence: suspect.into(),
        pending: false,
    }
}

fn show(ui: &AppWindow, count: usize, suspect: &str) {
    let view = support::client_view(InstanceRow {
        id: "an-id".into(),
        ..InstanceRow::default()
    });
    support::show(ui, vec![view], vec![support::pane(1, 0, "Mods")]);
    let rows: Vec<ModRow> = (0..count).map(|index| mod_row(index, suspect)).collect();
    support::update_host(ui, 0, |view| {
        view.mods = ModelRc::from(Rc::new(VecModel::from(rows)));
    });
    snapshot(ui);
}

fn window((width, height): (u32, u32)) -> AppWindow {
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
    ui.window().set_size(PhysicalSize::new(width, height));
    ui.show().expect("show");
    ui
}
