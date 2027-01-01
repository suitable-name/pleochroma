//! The constant lists are set once and the other lists keep their models.

use super::{BACKLIGHT_NAMES, CAMERA_NAMES, push_all};
use crate::gui::rough_colour::wizard::test_fixtures::{Planner, shown_fit_state, wizard};
use pleochroma::color::led::LedKind;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model as _;

#[test]
fn the_constant_lists_survive_a_step_change() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), shown_fit_state());
        push_all(&host);
        let w = &host.window;
        let titles = w.get_step_titles();
        let checklist = w.get_checklist();
        let cameras = w.get_camera_names();
        let backlights = w.get_backlight_names();
        let leds = w.get_led_names();
        let shapes = w.get_shape_names();
        let step_ok = w.get_step_ok();
        let slots = w.get_slots();
        let views = w.get_view_rows();
        let zones = w.get_zone_rows();

        w.invoke_go_step(0);
        push_all(&host);

        assert_eq!(w.get_step_titles(), titles);
        assert_eq!(w.get_checklist(), checklist);
        assert_eq!(w.get_camera_names(), cameras);
        assert_eq!(w.get_backlight_names(), backlights);
        assert_eq!(w.get_led_names(), leds);
        assert_eq!(w.get_shape_names(), shapes);
        assert_eq!(w.get_step_ok(), step_ok);
        assert_eq!(w.get_slots(), slots);
        assert_eq!(w.get_view_rows(), views);
        assert_eq!(w.get_zone_rows(), zones);
        assert_eq!(titles.row_count(), 8);
        // The window switches on the index of these two choices.
        assert_eq!(CAMERA_NAMES.len(), 3);
        assert_eq!(BACKLIGHT_NAMES.len(), 3);
        assert_eq!(checklist.row_count(), 5);
        assert_eq!(cameras.row_count(), CAMERA_NAMES.len());
        assert_eq!(backlights.row_count(), BACKLIGHT_NAMES.len());
        assert_eq!(leds.row_count(), LedKind::ALL.len());
        assert_eq!(shapes.row_count(), 5);
        assert!(!w.get_iterations_hint().is_empty());
    });
}
