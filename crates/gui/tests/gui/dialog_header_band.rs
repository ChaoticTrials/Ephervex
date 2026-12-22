//! The colored header band of a dialog meets the frame's outline along the
//! outline's inner curve, with none of the frame's fill between them.

use crate::support;

use ephervex_gui::ui::{AppWindow, InstanceRow, Theme};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalSize, PhysicalSize, Rgba8Pixel, SharedPixelBuffer};

type Pixel = [u8; 3];

// The gap between two nearly equal curves is under a pixel at scale 1.
const SCALE: u16 = 4;
const WINDOW: (u16, u16) = (1280, 800);
const DIALOG_WIDTH: f32 = 900.0;
// Above and below a dialog that fills the window's height.
const DIALOG_MARGIN: f32 = 40.0;
// How far from an edge, in logical pixels, a pixel is free of antialiasing.
const CLEAR: f32 = 0.35;

fn window() -> AppWindow {
    let ui = support::test_window();
    ui.window().dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: f32::from(SCALE),
    });
    // The testing backend sizes its buffer and its window as if at scale 1, so
    // the window is told its logical size again.
    ui.window().set_size(PhysicalSize::new(
        u32::from(WINDOW.0 * SCALE),
        u32::from(WINDOW.1 * SCALE),
    ));
    ui.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(f32::from(WINDOW.0), f32::from(WINDOW.1)),
    });
    support::show_client(
        &ui,
        InstanceRow {
            id: "client".into(),
            ..InstanceRow::default()
        },
        "Overview",
    );
    ui.set_add_mods_host(0);
    ui
}

fn render(ui: &AppWindow) -> SharedPixelBuffer<Rgba8Pixel> {
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render")
}

fn rgb(color: slint::Color) -> Pixel {
    [color.red(), color.green(), color.blue()]
}

#[test]
fn dialog_header_bands_follow_the_frame_inner_corner() {
    let ui = window();
    let theme = ui.global::<Theme>();
    let outer = theme.get_dialog_radius();
    let inner = outer - theme.get_strong_border_width();
    let outline = rgb(theme.get_border_strong());
    let left = (f32::from(WINDOW.0) - DIALOG_WIDTH) / 2.0;
    for (modal, band) in [
        ("create-instance", rgb(theme.get_background())),
        ("create-server", rgb(theme.get_state_stopped())),
        ("add-mods", rgb(theme.get_state_running())),
    ] {
        ui.set_modal(modal.into());
        let image = render(&ui);
        // The corner circle's center, and the direction the corner faces.
        for (center, facing) in [(left + outer, -1.0), (left + DIALOG_WIDTH - outer, 1.0)] {
            let mut checked = (0, 0);
            let steps = (0_u16..).map(|step| (f32::from(step) + 0.5) / f32::from(SCALE));
            for up in steps.clone().take_while(|up| *up < outer) {
                for across in steps.clone().take_while(|across| *across < outer) {
                    let distance = across.hypot(up);
                    let expected = if distance < inner - CLEAR {
                        checked.0 += 1;
                        band
                    } else if distance > inner + CLEAR && distance < outer - CLEAR {
                        checked.1 += 1;
                        outline
                    } else {
                        continue;
                    };
                    let x = (center + facing * across) * f32::from(SCALE);
                    let y = (DIALOG_MARGIN + outer - up) * f32::from(SCALE);
                    // Both are positive and inside the window.
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let (x, y) = (x.floor() as usize, y.floor() as usize);
                    let at = image.as_slice()[y * image.width() as usize + x];
                    assert_eq!(
                        [at.r, at.g, at.b],
                        expected,
                        "{modal}: {across} across and {up} up from the corner's center"
                    );
                }
            }
            assert!(checked.0 > 0 && checked.1 > 0, "{modal}: {checked:?}");
        }
    }
}
