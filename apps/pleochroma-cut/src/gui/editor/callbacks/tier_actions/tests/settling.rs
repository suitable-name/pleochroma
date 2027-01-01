//! Detach, Complete Orbit, Generate and Mirror apply the waiting edits before their own.

use std::{cell::RefCell, rc::Rc};

use pleochroma_cut_core::{Design, Edit, History};
use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
use pleochroma_editor::{EditorSession, loading::parse_step_series_form};
use slint::ComponentHandle as _;

use super::super::{nudge::setup_nudge_angle_callback, tier_list::setup_tier_list_callbacks};
use crate::{
    EditorModel, RelationModel,
    gui::editor::{
        BUSY_EDIT_TEXT,
        callbacks::test_window::{TestWindow, round_brilliant},
    },
};

/// The sentence of a symmetry order that does not divide the index gear.
const STEP_WARNING: &str = "The symmetry order does not divide the index gear, so the added \
     facets fall between the teeth of the index wheel.";

/// The window over `design` with the tier list's handlers wired.
fn tier_window(design: Design) -> TestWindow {
    let w = TestWindow::on(design);
    setup_tier_list_callbacks(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    w
}

/// The round brilliant with one position of the star tier, so its orbit is incomplete.
fn incomplete_star() -> Design {
    let mut design = round_brilliant();
    design.tiers[1].indices = vec![6.0];
    design
}

/// The five actions, each on tier `detach`, `orbit` or `mirror`, the two Generate actions
/// with `count` tiers.
fn five_actions(w: &TestWindow, rows: [i32; 3], count: i32) -> [Box<dyn Fn() + '_>; 5] {
    let [detach, orbit, mirror] = rows;
    [
        Box::new(move || w.ui.global::<EditorModel>().invoke_toggle_detach(detach)),
        Box::new(move || w.ui.global::<EditorModel>().invoke_complete_orbit(orbit)),
        Box::new(move || {
            w.ui.global::<EditorModel>().invoke_generate_step_series(
                "S".into(),
                "-40".into(),
                "2".into(),
                count.to_string().into(),
                "0, 24".into(),
                "0.6".into(),
            );
        }),
        Box::new(move || {
            w.ui.global::<RelationModel>()
                .invoke_generate_step_series_linked(
                    "S".into(),
                    "-40".into(),
                    "2".into(),
                    count.to_string().into(),
                    "0, 24".into(),
                    "0.6".into(),
                );
        }),
        Box::new(move || {
            w.ui.global::<EditorModel>()
                .invoke_mirror_tier_to_other_block(mirror, "'".into());
        }),
    ]
}

#[test]
fn a_tier_action_stops_when_the_design_cannot_settle() {
    on_ui_thread(|| {
        let w = tier_window(incomplete_star());
        w.ui.global::<EditorModel>()
            .on_flush_pending_nudges(|| true);
        let before = w.state.borrow().design.clone();

        for (number, action) in five_actions(&w, [5, 1, 5], 3).iter().enumerate() {
            action();
            assert_eq!(w.state.borrow().design, before, "action {number}");
            assert_eq!(w.state.borrow().history_position(), 0, "action {number}");
            assert_eq!(w.message().0, BUSY_EDIT_TEXT, "action {number}");
            assert_eq!(w.planned_generation(), 0, "action {number}");
        }
    });
}

#[test]
fn the_design_is_free_while_a_tier_action_settles() {
    on_ui_thread(|| {
        let w = tier_window(incomplete_star());
        let asked = Calls::<bool>::default();
        let record = asked.sink();
        let state = Rc::clone(&w.state);
        w.ui.global::<EditorModel>()
            .on_flush_pending_nudges(move || {
                record(state.try_borrow_mut().is_ok());
                false
            });
        let before = w.state.borrow().design.clone();
        let refused_count = parse_step_series_form("-40", "2", 0, "0.6")
            .expect_err("no tier is no ladder")
            .to_string();
        let [detach, orbit, generate, linked, mirror] = five_actions(&w, [99, 99, 99], 0);

        let quiet = w.message();
        detach();
        assert_eq!(w.message(), quiet, "Detach of a row that is gone");
        orbit();
        assert_eq!(w.message().1, "error", "Complete Orbit of a row that is gone");
        for action in [generate, linked] {
            action();
            assert_eq!(w.message(), (refused_count.clone(), "error".to_owned()));
        }
        let said = w.message();
        mirror();
        assert_eq!(w.message(), said, "Mirror of a row that is gone");

        assert_eq!(asked.take(), [true; 5]);
        assert_eq!(w.state.borrow().design, before);
    });
}

#[test]
fn detach_applies_a_waiting_nudge_first() {
    on_ui_thread(|| {
        let w = tier_window(round_brilliant());
        setup_nudge_angle_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let angle = w.state.borrow().design.tiers[5].angle_deg;
        let label = EditorSession::with_history(round_brilliant(), History::new())
            .toggle_detach(5)
            .expect("the tier detaches")
            .expect("the tier is there")
            .label;
        let editor = w.ui.global::<EditorModel>();

        editor.invoke_nudge_angle(5, 0.125);
        editor.invoke_toggle_detach(5);
        pump(100);

        {
            let state = w.state.borrow();
            let tier = &state.design.tiers[5];
            assert!(
                (tier.angle_deg.abs() - angle.abs() - 0.125).abs() < 1e-9,
                "{}",
                tier.angle_deg
            );
            assert_eq!(tier.detached.len(), 8);
            assert_eq!(state.history_position(), 2);
        }
        // The newest message: a dropped nudge would have said so after this one.
        assert_eq!(w.message().0, format!("Detached {label}"));
    });
}

#[test]
fn the_orbit_warning_is_about_the_design_that_is_completed() {
    on_ui_thread(|| {
        let positions = |w: &TestWindow| w.state.borrow().design.tiers[1].indices.len();

        let w = tier_window(incomplete_star());
        let quiet = w.message();
        w.ui.global::<EditorModel>().invoke_complete_orbit(1);
        assert_eq!(positions(&w), 8);
        assert_eq!(w.message(), quiet);

        // The waiting edit changes the symmetry order: the sentence is read after it.
        let w = tier_window(incomplete_star());
        let state = Rc::clone(&w.state);
        let waiting = RefCell::new(Some(Edit::SetSchedule {
            gear_teeth: 96,
            symmetry_order: 7,
            mirror: false,
        }));
        w.ui.global::<EditorModel>()
            .on_flush_pending_nudges(move || {
                if let Some(edit) = waiting.borrow_mut().take() {
                    state.borrow_mut().apply(edit).expect("the schedule applies");
                }
                false
            });
        w.ui.global::<EditorModel>().invoke_complete_orbit(1);
        assert_eq!(positions(&w), 7);
        assert_eq!(w.message(), (STEP_WARNING.to_owned(), "warning".to_owned()));
    });
}
