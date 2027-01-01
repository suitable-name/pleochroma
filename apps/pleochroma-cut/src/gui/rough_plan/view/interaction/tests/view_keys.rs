//! The view keys, and the place a drag starts from.

use super::*;
use crate::gui::rough_plan::axis::start_turn;

#[test]
fn every_view_key_has_its_number() {
    for (number, key) in [
        (0, Some(ViewKey::Left)),
        (1, Some(ViewKey::Right)),
        (2, Some(ViewKey::Up)),
        (3, Some(ViewKey::Down)),
        (4, Some(ViewKey::ZoomIn)),
        (5, Some(ViewKey::ZoomOut)),
        (6, Some(ViewKey::Home)),
        (-1, None),
        (7, None),
    ] {
        assert_eq!(view_key_of(number), key, "{number}");
    }
}

#[test]
fn an_arrow_key_turns_the_view_whatever_lies_under_the_mouse() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let model = host.window.global::<RoughPlanModel>();
        let tip = axis_gizmo::handle_at(&host).expect("the handle is in the picture");
        host.session.borrow_mut().view.pointer = Some(tip);
        let before = pose_of(&host);
        let orientation = host.session.borrow().history.model.orientation;
        let revision = host.session.borrow().history.revision;

        model.invoke_view_key(0);
        assert_eq!(
            pose_of(&host),
            key_pose(before, ViewKey::Left, 800.0 / 600.0)
        );
        {
            let session = host.session.borrow();
            assert!(session.view.rehover);
            assert_eq!(session.history.model.orientation, orientation);
            assert_eq!(session.history.revision, revision);
        }

        model.invoke_view_key(6);
        assert_eq!(pose_of(&host), reset_pose(800.0 / 600.0));

        let pose = pose_of(&host);
        model.invoke_view_key(7);
        assert_eq!(pose_of(&host), pose, "no such key");
        host.session.borrow_mut().view.motion.dragging = true;
        model.invoke_view_key(1);
        assert_eq!(pose_of(&host), pose, "the button is held");
        host.session.borrow_mut().view.motion.dragging = false;

        // A stone under the hand: the camera alone turns.
        start_turn(&mut host.session.borrow_mut());
        host.session.borrow_mut().view.scene =
            Some(Arc::new(Scene::new(SceneKind::Fit(Box::default()))));
        model.set_selected_result(0);
        let layouts = host.session.borrow().run.shown.layouts.clone();
        model.invoke_view_key(1);
        assert_ne!(pose_of(&host), pose);
        assert_eq!(host.session.borrow().run.shown.layouts, layouts);
        close_planner_window();
    });
}

#[test]
fn a_drag_starts_where_the_button_went_down() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let model = host.window.global::<RoughPlanModel>();
        let tip = axis_gizmo::handle_at(&host).expect("the handle is in the picture");
        host.session.borrow_mut().view.pointer = Some((40.0, 40.0));

        model.invoke_view_drag_begin(tip.0, tip.1);
        {
            let session = host.session.borrow();
            assert!(session.view.press_on_handle);
            assert_eq!(session.view.pointer, Some(tip));
        }
        let pose = pose_of(&host);
        let orientation = host.session.borrow().history.model.orientation;
        model.invoke_view_orbit(20.0, 0.0);
        assert_ne!(host.session.borrow().history.model.orientation, orientation);
        assert_eq!(pose_of(&host), pose);
        model.invoke_view_drag_end();

        let moved = axis_gizmo::handle_at(&host).expect("the handle is in the picture");
        host.session.borrow_mut().view.pointer = Some(moved);
        model.invoke_view_drag_begin(40.0, 40.0);
        assert!(!host.session.borrow().view.press_on_handle);
        let orientation = host.session.borrow().history.model.orientation;
        let pose = pose_of(&host);
        model.invoke_view_orbit(20.0, 0.0);
        assert_ne!(pose_of(&host), pose);
        assert_eq!(host.session.borrow().history.model.orientation, orientation);
        model.invoke_view_drag_end();
        close_planner_window();
    });
}
