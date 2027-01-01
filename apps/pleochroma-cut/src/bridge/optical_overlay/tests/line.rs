//! The status line: who writes it, and when an overlay leaves it alone.

use super::*;

const OFF: &str = "Off";
const SOLID: &str = "Suspended - Solid Hatching Shows Critical-Angle Risk";

#[test]
fn a_press_into_the_picture_leaves_the_line_of_an_overlay_that_is_off_or_hidden() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &ctx);
        pump(50);
        let optical = ui.global::<OpticalModel>();
        let row = |line: &str, generation: u64| {
            optical.invoke_invalidate();
            assert_eq!(optical.get_status().as_str(), line);
            optical.invoke_refresh();
            assert_eq!(optical.get_status().as_str(), line);
            displayed(&ui, &ctx, generation, 64, 48);
            assert_eq!(optical.get_status().as_str(), line);
            assert_eq!(
                optical.get_aspect().to_bits(),
                (64.0_f32 / 48.0).to_bits()
            );
        };
        ui.global::<SolidPreviewModel>().set_view_mode(1);
        row(OFF, 1);

        optical.set_enabled(true);
        ui.global::<SolidPreviewModel>().set_view_mode(0);
        pump(50);
        pump(50);
        row(SOLID, 2);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_press_into_the_picture_hides_the_map_of_a_shown_overlay() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &ctx);
        let optical = ui.global::<OpticalModel>();
        optical.set_enabled(true);
        let mut width = 64;
        for mode in [1, 2] {
            ui.global::<SolidPreviewModel>().set_view_mode(mode);
            let hidden = |act: &dyn Fn()| {
                optical.set_ready(true);
                optical.set_hover_text("read-out".into());
                act();
                assert!(!optical.get_ready());
                assert_eq!(optical.get_hover_text().as_str(), "");
                assert_eq!(optical.get_status().as_str(), "Updating");
            };
            hidden(&|| optical.invoke_invalidate());
            hidden(&|| optical.invoke_refresh());
            width += 1;
            hidden(&|| displayed(&ui, &ctx, 1, width, 48));
            optical.set_ready(true);
            displayed(&ui, &ctx, 1, width, 48);
            assert!(optical.get_ready(), "the same stamp is no change");
        }
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_repeated_status_line_is_written_once() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let optical = ui.global::<OpticalModel>();
        let mut c = Controller::new();
        tick_controller(&ui, &mut c, &ctx);
        optical.set_status("probe".into());
        tick_controller(&ui, &mut c, &ctx);
        tick_controller(&ui, &mut c, &ctx);
        assert_eq!(optical.get_status().as_str(), "probe");

        optical.set_enabled(true);
        ui.global::<SolidPreviewModel>().set_view_mode(0);
        tick_controller(&ui, &mut c, &ctx);
        assert_eq!(optical.get_status().as_str(), SOLID);

        setup(&ui, &ctx);
        assert_eq!(optical.get_status().as_str(), OFF);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_line_follows_every_change_of_status_or_detail() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let optical = ui.global::<OpticalModel>();
        let mut line = (Status::Off, String::new());
        let mut set = |status, detail: &str| {
            status::set(&ui, &mut line, status, detail);
            optical.get_status().to_string()
        };
        assert_eq!(set(Status::Updating, ""), "Updating");
        assert_eq!(
            set(Status::Updating, "Camera Moving"),
            "Updating - Camera Moving"
        );
        optical.set_status("probe".into());
        assert_eq!(set(Status::Updating, "Camera Moving"), "probe");
        assert_eq!(
            set(Status::Ready, "Camera Moving"),
            "Ready - Camera Moving"
        );
        assert_eq!(line, (Status::Ready, "Camera Moving".to_owned()));

        let mut c = Controller::new();
        optical.set_ready(true);
        clear(&ui, &mut c, Status::Off, "");
        assert!(!optical.get_ready());
        optical.set_hover_text("x".into());
        clear(&ui, &mut c, Status::Off, "");
        assert_eq!(optical.get_hover_text().as_str(), "");
        optical.set_status("probe".into());
        clear(&ui, &mut c, Status::Off, "");
        assert_eq!(optical.get_status().as_str(), "probe");
    });
}

#[test]
fn a_window_without_a_controller_shows_its_frames() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Mutex::new(RenderContext::default());
        displayed(&ui, &ctx, 1, 64, 48);
        let optical = ui.global::<OpticalModel>();
        assert_eq!(optical.get_status().as_str(), OFF);
        assert_eq!(optical.get_aspect().to_bits(), 1.0_f32.to_bits());
    });
}
