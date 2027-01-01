//! One pick of a design asks the view for one picture.

use super::{
    super::{scene::RoughMesh, select_group, tests_frames::model_scene},
    planned, rough,
};
use crate::{RoughPlanModel, gui::rough_plan::host::close_planner_window};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle;
use std::sync::Arc;

#[test]
fn one_pick_asks_for_one_picture() {
    on_ui_thread(|| {
        let (_main, host) = planned(2);
        {
            let mut session = host.session.borrow_mut();
            session.view.scene = Some(model_scene());
            session.view.view_size = (800.0, 560.0);
            session.view.fit_result = Some(0);
            session.view.building = false;
        }
        let model = host.window.global::<RoughPlanModel>();
        let asked = || host.session.borrow().view.generation;
        let before = asked();

        assert!(select_group(&host, 0, 1));
        assert_eq!((model.get_selected_group(), asked()), (1, before + 1));
        assert!(!select_group(&host, 0, 1), "the second click clears it");
        assert_eq!((model.get_selected_group(), asked()), (-1, before + 2));
        model.invoke_legend_picked(1);
        assert_eq!((model.get_legend_selected(), asked()), (1, before + 3));
        model.invoke_legend_picked(-1);
        assert_eq!(asked(), before + 3);
        model.set_selected_result(-1);
        model.invoke_legend_picked(1);
        assert_eq!(asked(), before + 3, "no result is selected");
        assert!(!select_group(&host, 0, 9));
        assert!(!select_group(&host, 9, 0));
        assert_eq!(asked(), before + 3);

        assert!(select_group(&host, 1, 0));
        assert_eq!(
            (model.get_selected_result(), model.get_selected_group()),
            (1, 0)
        );

        model.set_selected_result(0);
        model.set_selected_group(-1);
        {
            let mut session = host.session.borrow_mut();
            session.view.fit_result = Some(0);
            session.view.building = true;
        }
        let waiting = asked();
        assert!(select_group(&host, 0, 0));
        assert_eq!((model.get_selected_group(), asked()), (0, waiting));

        // The drawing of the result failed: it is drawn again.
        {
            let mut session = host.session.borrow_mut();
            session.view.building = false;
            session.view.fit_result = None;
            session.view.rough_mesh = Some(Arc::new(RoughMesh::new(rough(10.0))));
        }
        assert!(select_group(&host, 0, 1));
        {
            let session = host.session.borrow();
            assert_eq!(session.view.fit_result, Some(0));
            assert!(session.view.building);
        }
        close_planner_window();
    });
}
