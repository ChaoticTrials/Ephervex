//! A list scrolled inside an outlined card never paints over its outline, and
//! staying inside it makes a short list no taller.

#![allow(clippy::panic)]

use i_slint_backend_testing::{TestingBackend, TestingBackendOptions};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};

slint::slint! {
    import { CardScroll } from "../../ui/components/surface.slint";
    import { Theme } from "../../ui/theme.slint";

    export component ScrollProbe inherits Window {
        out property <int> inset-px: 6;
        background: Theme.surface;
        Rectangle {
            x: 10px;
            y: 10px;
            width: 200px;
            height: 120px;
            border-radius: Theme.card-radius;
            border-width: Theme.strong-border-width;
            border-color: Theme.border-strong;
            background: Theme.background;
            CardScroll {
                inset: 6px;
                VerticalLayout {
                    padding-left: 6px;
                    padding-right: 6px;
                    spacing: 4px;
                    alignment: start;
                    for index in 8 : Rectangle {
                        height: 40px;
                        background: Theme.accent;
                    }
                }
            }
        }
    }

    export component ShortProbe inherits Window {
        out property <length> card-height: card.height;
        VerticalLayout {
            alignment: start;
            card := Rectangle {
                max-height: 40px;
                CardScroll {
                    inset: 9px;
                    VerticalLayout {
                        Rectangle { height: 19px; }
                    }
                }
            }
        }
    }
}

fn row(image: &SharedPixelBuffer<Rgba8Pixel>, y: usize) -> Vec<[u8; 3]> {
    image.as_slice()[y * image.width() as usize..][10..210]
        .iter()
        .map(|pixel| [pixel.r, pixel.g, pixel.b])
        .collect()
}

#[test]
fn scrolled_rows_stay_clear_of_the_outline_at_both_ends() {
    slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
        renderer_name: Some("software".into()),
        mock_time: true,
        threading: false,
    })))
    .expect("testing backend");
    let ui = ScrollProbe::new().expect("window");
    ui.window().set_size(slint::PhysicalSize::new(220, 140));
    ui.show().expect("show");
    slint::platform::update_timers_and_animations();
    let resting = ui.window().take_snapshot().expect("render");

    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(100.0, 70.0),
            delta_x: 0.0,
            delta_y: -26.0,
        });
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerExited);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_secs(1));
    let scrolled = ui.window().take_snapshot().expect("render");

    // A column across the rows and the gaps between them.
    let moved = (20..120).any(|y| row(&resting, y) != row(&scrolled, y));
    assert!(moved, "the list scrolled");
    let inset = usize::try_from(ui.get_inset_px()).expect("a positive inset");
    for offset in 0..inset {
        let top = 10 + offset;
        let bottom = 129 - offset;
        assert_eq!(row(&resting, top), row(&scrolled, top), "row {top}");
        assert_eq!(
            row(&resting, bottom),
            row(&scrolled, bottom),
            "row {bottom}"
        );
    }
}

/// The toolkit's scroll view is at least 50px tall, which outranks a smaller
/// maximum, and the insets have to count towards it rather than add to it.
#[test]
fn a_short_list_is_no_taller_than_the_scroll_view_it_holds() {
    slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
        renderer_name: Some("software".into()),
        mock_time: true,
        threading: false,
    })))
    .expect("testing backend");
    let ui = ShortProbe::new().expect("window");
    ui.window().set_size(slint::PhysicalSize::new(220, 200));
    ui.show().expect("show");
    slint::platform::update_timers_and_animations();
    ui.window().take_snapshot().expect("render");

    assert!(
        (ui.get_card_height() - 50.0).abs() < 0.5,
        "{}",
        ui.get_card_height()
    );
}
