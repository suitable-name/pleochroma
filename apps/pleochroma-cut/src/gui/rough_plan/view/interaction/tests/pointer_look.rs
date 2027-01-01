//! What the pointer's place looks like and says.

use super::*;
use crate::{
    RoughPlannerWindow,
    gui::rough_plan::{axis, view::click_meaning_changed},
};
use pleochroma_cut_ui_units::{Calls, keys};
use std::cell::Cell;

const HANDLE_SENTENCE: &str = "Drag to turn the crystal axis";
const FACE_PICK_SENTENCE: &str = "Click a face of the rough to set the crystal axis along it";

/// The mark of the planner's frame.
fn mark(host: &Rc<Host>) -> Hover {
    host.session.borrow().view.hover
}

#[test]
fn a_tool_hint_carries_no_mark_and_no_tooltip() {
    let calls = Cell::new(0_u32);
    let below = || {
        calls.set(calls.get() + 1);
        PointerLook {
            mark: Hover::Facet(4),
            hint: FACE_HINT.to_string(),
            tip: None,
        }
    };

    assert!(look_of(&ToolHover::Dragging, below).is_none());
    assert_eq!(calls.get(), 0);

    let look = look_of(&ToolHover::Hint("x"), below).expect("a look");
    assert_eq!(look.mark, Hover::None);
    assert_eq!(look.hint, "x");
    assert!(look.tip.is_none());
    assert_eq!(calls.get(), 0);

    let look = look_of(&ToolHover::Free, below).expect("a look");
    assert_eq!(look.mark, Hover::Facet(4));
    assert_eq!(look.hint, FACE_HINT);
    assert_eq!(calls.get(), 1);
}

#[test]
fn the_look_goes_when_the_pointer_reaches_a_handle() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let model = host.window.global::<RoughPlanModel>();
        let edge = top_front_edge(&host);

        model.invoke_view_hover(edge.0, edge.1);
        assert!(model.get_hover_tip_visible());
        assert_eq!(
            model.get_hover_tip_title().as_str(),
            "Click to cut the edge Top-Front"
        );
        assert_eq!(
            model.get_view_hint().as_str(),
            "Click to cut edge Top-Front"
        );
        assert_eq!(mark(&host), Hover::Box(BoxTarget::Edge(0)));

        let tip = axis_gizmo::handle_at(&host).expect("the handle is in the picture");
        model.invoke_view_hover(tip.0, tip.1);
        assert!(!model.get_hover_tip_visible());
        assert_eq!(model.get_view_hint().as_str(), HANDLE_SENTENCE);
        assert_eq!(mark(&host), Hover::None);

        model.invoke_view_drag_begin(tip.0, tip.1);
        assert_eq!(model.get_view_hint().as_str(), "");
        model.set_view_hint("kept".into());
        model.invoke_view_hover(edge.0, edge.1);
        assert!(!model.get_hover_tip_visible());
        assert_eq!(mark(&host), Hover::None);
        assert_eq!(model.get_view_hint().as_str(), "kept");

        model.invoke_view_drag_end();
        model.invoke_view_hover(-1.0, -1.0);
        assert_eq!(model.get_view_hint().as_str(), "");
        assert_eq!(host.session.borrow().view.pointer, None);
        close_planner_window();
    });
}

#[test]
fn a_cancelled_pick_takes_its_hint_along() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let model = host.window.global::<RoughPlanModel>();
        let hint = || model.get_view_hint().to_string();
        host.session.borrow_mut().view.pointer = Some((430.0, 330.0));

        model.invoke_axis_pick_start(1);
        assert_eq!(hint(), FACE_PICK_SENTENCE);
        model.invoke_axis_pick_start(2);
        assert_eq!(hint(), "Click the first end of the edge");
        axis::set_pick(&host, PickMode::EdgeSecond([0.0; 3]));
        assert_eq!(hint(), "Click the second end of the edge");
        model.invoke_axis_pick_start(0);
        assert_eq!(hint(), "");

        model.invoke_view_hover(-1.0, -1.0);
        model.invoke_axis_pick_start(1);
        model.invoke_axis_pick_start(0);
        assert_eq!(hint(), "");

        host.session.borrow_mut().view.pointer = Some((430.0, 330.0));
        face_mode(&host);
        model.invoke_view_toggles_changed();
        assert_eq!(hint(), FACE_HINT);
        assert_eq!(mark(&host), Hover::Facet(3));
        model.set_face_from_view_armed(false);
        model.invoke_view_toggles_changed();
        assert_eq!(hint(), "");
        assert_eq!(mark(&host), Hover::None);

        model.set_view_hint("kept".into());
        axis::set_pick(&host, PickMode::Off);
        assert_eq!(hint(), "kept", "no lookup without a change of the pick");

        model.set_face_from_view_armed(true);
        model.invoke_view_toggles_changed();
        assert_eq!(mark(&host), Hover::Facet(3));
        model.set_running(true);
        model.set_face_from_view_armed(false);
        click_meaning_changed(&host);
        assert_eq!(hint(), LOCKED_HINT);
        assert_eq!(mark(&host), Hover::None);
        close_planner_window();
    });
}

#[test]
fn a_zone_handle_puts_the_axis_handle_out() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let tip = axis_gizmo::handle_at(&host).expect("the handle is in the picture");

        assert_eq!(
            axis_gizmo::hover(&host, tip.0, tip.1),
            ToolHover::Hint(HANDLE_SENTENCE)
        );
        assert!(axis_gizmo::handle_is_lit());
        // What `hover` asks for while a zone handle has the pointer.
        assert_eq!(axis_gizmo::hover(&host, -1.0, -1.0), ToolHover::Free);
        assert!(!axis_gizmo::handle_is_lit());

        let _ = axis_gizmo::hover(&host, tip.0, tip.1);
        assert!(axis_gizmo::handle_is_lit());
        host.session.borrow_mut().axis.pick = PickMode::Face;
        assert_eq!(
            axis_gizmo::hover(&host, tip.0, tip.1),
            ToolHover::Hint(FACE_PICK_SENTENCE)
        );
        assert!(!axis_gizmo::handle_is_lit());
        close_planner_window();
    });
}

#[test]
fn escape_and_the_button_tell_the_view_that_the_click_changed() {
    on_ui_thread(|| {
        let window = RoughPlannerWindow::new().expect("the window is built");
        let model = window.global::<RoughPlanModel>();
        let toggled: Calls<bool> = Calls::default();
        let sink = toggled.sink();
        let weak = window.as_weak();
        model.on_view_toggles_changed(move || {
            if let Some(window) = weak.upgrade() {
                sink(window.global::<RoughPlanModel>().get_face_from_view_armed());
            }
        });
        let picks: Calls<i32> = Calls::default();
        model.on_axis_pick_start(picks.sink());

        model.set_face_from_view_armed(true);
        keys(&window, "Escape");
        assert_eq!(toggled.take(), [false]);

        model.set_axis_pick(1);
        keys(&window, "Escape");
        assert_eq!(picks.take(), [0]);
        assert_eq!(toggled.take(), [] as [bool; 0]);
    });
}
