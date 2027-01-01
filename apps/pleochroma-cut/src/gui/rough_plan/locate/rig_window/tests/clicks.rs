//! A calibration click changes rows in place.

use super::*;

#[test]
fn a_calibration_click_keeps_the_photo_rows() {
    on_ui_thread(|| {
        let host = create().expect("the rig window is built");
        host.state.borrow_mut().photos[0] = Some(photo_of([4000, 3000]));
        push_all(&host);
        let window = &host.window;
        let kept = (
            window.get_slots(),
            window.get_markers(),
            window.get_calib_rows(),
        );

        window.set_mode_index(0);
        window.invoke_canvas_clicked(0.5, 0.5);
        window.invoke_canvas_clicked(0.5, 0.5);

        assert!(kept.0 == window.get_slots(), "slots");
        assert!(kept.1 == window.get_markers(), "markers");
        assert!(kept.2 == window.get_calib_rows(), "calibration rows");
        let status = window.get_slots().row_data(0).map(|row| row.status.to_string());
        assert_eq!(status.as_deref(), Some("edges 1"));
        assert_eq!(window.get_markers().row_count(), 2);
        assert_eq!(window.get_paths().row_count(), 1);
        crate::gui::window_local::release_all();
    });
}
