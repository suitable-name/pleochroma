//! A stone turned by hand while the rows of its list land again.

use super::*;
use crate::gui::rough_plan::{
    axis::start_turn,
    editor_link::tests::memory_db,
    host::{close_planner_window, host_for_test},
};
use glam::DVec3;

#[test]
fn rows_that_land_again_leave_the_turn_and_the_design_row_alone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        start_turn(&mut host.session.borrow_mut());
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_result(0);
        model.set_selected_group(0);
        axis::sync(&host);
        assert_eq!(model.get_free_stone(), 0);
        let planned = host.session.borrow().run.shown.layouts[0].clone();
        let shown = || host.session.borrow().run.shown.layouts[0].clone();
        let drag = || {
            let turned = axis::turn(&host, DVec3::X, DVec3::Y, 30.0, 0.0);
            axis::finish_turn(&host);
            turned
        };

        assert_eq!(drag(), Some(0));
        let first = shown();
        assert_ne!(first, planned);
        assert!(model.get_can_undo());

        publish_refresh(&host, super::tests::empty_rendered());
        assert_eq!(model.get_selected_result(), 0);
        assert_eq!(model.get_selected_group(), 0);
        assert_eq!(model.get_free_stone(), 0);
        assert!(axis::is_turning(&host));

        assert_eq!(drag(), Some(0));
        assert_ne!(shown(), first);

        for expected in [&first, &planned] {
            let mut session = host.session.borrow_mut();
            assert!(session.history.undo_step());
            session.after_history();
            assert_eq!(&session.run.shown.layouts[0], expected);
        }

        model.set_selected_result(-1);
        axis::sync(&host);
        assert_eq!(model.get_free_stone(), -1);
        assert!(host.session.borrow().axis.free.is_none());
        close_planner_window();
    });
}
