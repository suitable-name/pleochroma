//! Adopt All, Adopt Selected, Pin and Mirror apply the waiting edits before their own.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle as _;

use super::super::{
    adopt::{setup_adopt_all_callback, setup_adopt_selected_callback, setup_pin_to_mast_callback},
    facet_editing::setup_tier_mirror_indices_callback,
};
use crate::{
    EditorModel, TypedDrafts,
    gui::{
        editor::callbacks::test_window::{TestWindow, round_brilliant},
        solid_preview::preview_state::LastSolved,
    },
};

/// The wait message of Pin.
const WAIT_TEXT: &str = "Wait for the current design to finish solving before pinning.";

/// The wired tier buttons over the round brilliant: imported meets on the two pavilion tiers,
/// both ticked, the pavilion mains on a set with a mirror image of its own, and the masts of the
/// design held for its generation.
fn button_window() -> TestWindow {
    let mut design = round_brilliant();
    for row in [5, 6] {
        design.tiers[row].imported_meet = Some(MeetConstraint::MeetNamed(vec!["Girdle".into()]));
    }
    design.tiers[5].indices = vec![3.0, 15.0, 27.0, 39.0, 51.0, 63.0, 75.0, 87.0];
    let masts = design.solve().expect("every tier is pinned");
    let w = TestWindow::on(design);
    w.state.borrow_mut().multi_selected = BTreeSet::from([5, 6]);
    let generation = w.state.borrow().current_generation();
    *w.solid_last_solved.lock().expect("not poisoned") =
        Some(LastSolved::without_design(generation, masts));
    let (ui, state) = (&w.ui, &w.state);
    let (render, preview, solved) = (&w.render_ctx, &w.preview_state, &w.solid_last_solved);
    setup_adopt_all_callback(ui, state, render);
    setup_adopt_selected_callback(ui, state, render);
    setup_pin_to_mast_callback(ui, state, render, preview, solved);
    setup_tier_mirror_indices_callback(ui, state, render, preview, solved);
    w
}

/// Makes the first settle step apply a waiting angle change of the pavilion mains.
fn a_waiting_angle_change(w: &TestWindow) {
    let state = Rc::clone(&w.state);
    let done = Cell::new(false);
    w.ui.global::<TypedDrafts>().on_settle(move || {
        if !done.replace(true) {
            state
                .borrow_mut()
                .apply(Edit::RetargetAngles {
                    changes: vec![(5, -41.0, -41.125)],
                })
                .expect("the angle applies");
        }
        0
    });
}

/// The angle of the pavilion mains and their indices in ascending order.
fn pavilion(w: &TestWindow) -> (f64, Vec<f64>) {
    let state = w.state.borrow();
    let tier = &state.design.tiers[5];
    let mut indices = tier.indices.clone();
    indices.sort_by(f64::total_cmp);
    (tier.angle_deg, indices)
}

/// Eight positions twelve teeth apart, from `first`.
fn eight_from(first: f64) -> Vec<f64> {
    (0..8).map(|k| f64::from(k).mul_add(12.0, first)).collect()
}

#[test]
fn the_tier_buttons_settle_first_and_stop_at_a_refused_text() {
    on_ui_thread(|| {
        let w = button_window();
        let before = format!("{:?}", w.state.borrow().design);
        let message = w.message();
        let asked = Rc::new(RefCell::new(Vec::new()));
        w.ui.global::<TypedDrafts>().on_settle({
            let asked = Rc::clone(&asked);
            let state = Rc::clone(&w.state);
            move || {
                asked.borrow_mut().push(state.try_borrow_mut().is_ok());
                2
            }
        });
        let editor = w.ui.global::<EditorModel>();

        editor.invoke_adopt_all();
        editor.invoke_adopt_selected();
        editor.invoke_pin_to_mast(5);
        editor.invoke_tier_mirror_indices(5);

        assert_eq!(*asked.borrow(), [true; 4]);
        assert_eq!(format!("{:?}", w.state.borrow().design), before);
        assert_eq!(w.state.borrow().history_position(), 0);
        assert_eq!(w.message(), message);
    });
}

#[test]
fn a_tier_button_works_on_the_settled_design() {
    on_ui_thread(|| {
        let w = button_window();
        a_waiting_angle_change(&w);
        w.ui.global::<EditorModel>().invoke_tier_mirror_indices(5);
        assert_eq!(pavilion(&w), (-41.125, eight_from(9.0)));
        assert!(w.state.borrow_mut().undo().expect("the mirror is undone").is_some());
        assert_eq!(pavilion(&w), (-41.125, eight_from(3.0)));
        assert!(w.state.borrow_mut().undo().expect("the angle is undone").is_some());
        assert_eq!(pavilion(&w), (-41.0, eight_from(3.0)));

        // The held masts are those of the design before the waiting edit: Pin waits.
        let w = button_window();
        a_waiting_angle_change(&w);
        w.ui.global::<EditorModel>().invoke_pin_to_mast(5);
        assert_eq!(w.message(), (WAIT_TEXT.to_owned(), "warning".to_owned()));
        assert_eq!(w.state.borrow().history_position(), 1);
        assert_eq!(pavilion(&w), (-41.125, eight_from(3.0)));
    });
}
