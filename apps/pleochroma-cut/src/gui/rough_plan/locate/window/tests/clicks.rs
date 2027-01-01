//! A click on the photo changes rows in place and leaves the other lists alone.

use super::super::state::Report;
use super::*;
use crate::locate_io::report::Row;

#[test]
fn a_click_replaces_no_list() {
    on_ui_thread(|| {
        let host = create().expect("the locate window is built");
        host.state.borrow_mut().photos[0] = Some(photo_of("view.png", [40, 30]));
        push_all(&host);
        let window = &host.window;
        let kept = (
            window.get_slots(),
            window.get_rig_names(),
            window.get_records(),
            window.get_markers(),
            window.get_paths(),
            window.get_align_rows(),
            window.get_solve_rows(),
        );
        let check = |step: &str, status: &str, markers: usize, paths: usize| {
            assert!(kept.0 == window.get_slots(), "{step}: slots");
            assert!(kept.1 == window.get_rig_names(), "{step}: rigs");
            assert!(kept.2 == window.get_records(), "{step}: records");
            assert!(kept.3 == window.get_markers(), "{step}: markers");
            assert!(kept.4 == window.get_paths(), "{step}: paths");
            assert!(kept.5 == window.get_align_rows(), "{step}: alignment");
            assert!(kept.6 == window.get_solve_rows(), "{step}: solution");
            let shown = window.get_slots().row_data(0).map(|row| row.status.to_string());
            assert_eq!(shown.as_deref(), Some(status), "{step}");
            assert_eq!(window.get_markers().row_count(), markers, "{step}");
            assert_eq!(window.get_paths().row_count(), paths, "{step}");
        };

        window.invoke_canvas_clicked(0.5, 0.5);
        check("click", "mark", 1, 0);
        window.invoke_undo_click();
        check("undo", "", 0, 0);
        window.invoke_mode_changed(3);
        for (fx, fy) in [(0.2, 0.2), (0.8, 0.2), (0.5, 0.8)] {
            window.invoke_canvas_clicked(fx, fy);
        }
        check("outline", "outline 3", 3, 1);
        window.invoke_clear_view();
        check("clear", "", 0, 0);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn an_edit_that_changes_nothing_pushes_nothing() {
    on_ui_thread(|| {
        let host = create().expect("the locate window is built");
        push_all(&host);
        let window = &host.window;
        let rows = || {
            (
                window.get_slots().iter().collect::<Vec<_>>(),
                window.get_markers().iter().collect::<Vec<_>>(),
            )
        };
        let before = rows();
        window.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(rows(), before, "no photo");

        {
            let mut state = host.state.borrow_mut();
            state.photos[0] = Some(photo_of("view.png", [40, 30]));
            state.job = Some(1);
        }
        push_all(&host);
        let before = rows();
        window.invoke_canvas_clicked(0.5, 0.5);
        window.invoke_undo_click();
        window.invoke_clear_view();
        assert_eq!(rows(), before, "a job runs");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_reports_follow_a_mark() {
    on_ui_thread(|| {
        let host = create().expect("the locate window is built");
        {
            let line = |text: &str| Row {
                text: text.to_owned(),
                warn: false,
            };
            let mut state = host.state.borrow_mut();
            state.photos[0] = Some(photo_of("view.png", [40, 30]));
            state.align_report = Report {
                text: "Aligned.".to_owned(),
                rows: vec![line("one"), line("two")],
            };
            state.solve_report = Report {
                text: "Solved.".to_owned(),
                rows: vec![line("three")],
            };
        }
        push_all(&host);
        let window = &host.window;
        let align_rows = window.get_align_rows();

        window.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(window.get_solve_text().as_str(), "");
        assert!(!window.get_can_accept());
        assert_eq!(window.get_align_text().as_str(), "Aligned.");
        assert_eq!(window.get_align_rows().row_count(), 2);

        window.invoke_mode_changed(3);
        window.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(window.get_align_text().as_str(), "");
        assert!(align_rows == window.get_align_rows(), "the same list");
        assert_eq!(window.get_align_rows().row_count(), 0);
        crate::gui::window_local::release_all();
    });
}
