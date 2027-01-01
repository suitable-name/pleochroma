//! A selection that lost its tier blanks the Tier form and opens no design, and what the
//! cutter reads about a removal.

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    EditorSession,
    session::{REMOVE_ANYWAY_TITLE, removal_toast_text},
};
use slint::ComponentHandle as _;

use super::super::{
    misc::{adjust_selection_after_remove, clamp_selection_to_tier_count},
    tier_crud::{setup_remove_multi_selected_callback, setup_remove_tier_callback},
};
use crate::{
    EditorModel, MainWindow,
    gui::editor::callbacks::test_window::{TestWindow, round_brilliant},
};

/// A tier at `angle_deg` and `indices` with the given constraint and nothing else.
fn tier(
    name: &str,
    angle_deg: f64,
    indices: &[f64],
    constraint: MeetConstraint,
) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// The window with `design` open and the tier table's Delete wired.
fn removing_window(design: Design) -> TestWindow {
    let w = TestWindow::on(design);
    setup_remove_tier_callback(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    w
}

/// The message after the row at `position` of `design` is removed, as (text, kind).
fn removal_message(design: Design, position: usize) -> (String, String) {
    let w = removing_window(design);
    w.ui.global::<EditorModel>()
        .invoke_remove_tier(i32::try_from(position).expect("a small row"));
    w.message()
}

/// Three tiers: `C1` at 30 degrees, `C2` following `C1 + 2`, and `P1` at -41.
fn driven_design() -> Design {
    let mut session = EditorSession::fresh();
    for (name, angle) in [("C1", 30.0), ("C2", 32.0), ("P1", -41.0)] {
        let added = tier(
            name,
            angle,
            &[0.0, 24.0],
            MeetConstraint::ScaleReference(0.65),
        );
        let index = session.design.tiers.len();
        session
            .apply(Edit::AddTier { index, tier: added })
            .expect("the tier is added");
    }
    session
        .set_tier_relation(1, "C1 + 2")
        .expect("the relation is read")
        .expect("the relation is new");
    session.design
}

/// `P1` pinned and `P2` meeting it by name.
fn design_with_a_dependant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        vec![
            tier("P1", -40.0, &[0.0], MeetConstraint::ScaleReference(0.5)),
            tier(
                "P2",
                -40.0,
                &[0.0],
                MeetConstraint::MeetNamed(vec!["P1".to_string()]),
            ),
        ],
    )
}

#[test]
fn the_removal_note_is_the_sessions_sentence() {
    on_ui_thread(|| {
        let info = |text: &str| (text.to_string(), "info".to_string());
        assert_eq!(
            removal_message(round_brilliant(), 0),
            info("Removed Table (1 facet), Undo")
        );
        assert_eq!(
            removal_message(round_brilliant(), 5),
            info("Removed Pavilion Main (8 facets), Undo")
        );
        assert_eq!(
            removal_message(driven_design(), 0),
            info(
                "Removed C1 (2 facets), Undo. Removed the relation of C2; its angle stays as \
                 it is."
            )
        );

        let concave = Design::concave_fixture();
        let first = &concave.concave_tiers[0];
        let expected = removal_toast_text(&first.name, first.indices.len());
        let position = concave.tiers.len();
        assert_eq!(removal_message(concave, position), info(&expected));

        let w = removing_window(round_brilliant());
        w.ui.global::<EditorModel>().invoke_remove_tier(99);
        assert_eq!(w.message().1, "error");
        assert_eq!(w.state.borrow().design.tiers.len(), 8);
    });
}

#[test]
fn a_refused_removal_asks_with_the_sessions_title() {
    on_ui_thread(|| {
        let asked = |w: &TestWindow| {
            w.ui.global::<EditorModel>()
                .get_write_confirm_heading()
                .to_string()
        };
        // A question still waiting from another window would keep this one off screen.
        crate::gui::window_release::release_window_state();

        let w = removing_window(design_with_a_dependant());
        let before = w.state.borrow().design.clone();
        w.ui.global::<EditorModel>().invoke_remove_tier(0);
        assert_eq!(asked(&w), REMOVE_ANYWAY_TITLE);
        assert_eq!(w.state.borrow().design, before);
        crate::gui::window_release::release_window_state();

        let w = TestWindow::on(design_with_a_dependant());
        setup_remove_multi_selected_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        w.state.borrow_mut().multi_selected.insert(0);
        let before = w.state.borrow().design.clone();
        w.ui.global::<EditorModel>().invoke_remove_multi_selected();
        assert_eq!(asked(&w), REMOVE_ANYWAY_TITLE);
        assert_eq!(w.state.borrow().design, before);
        crate::gui::window_release::release_window_state();
    });
}

/// The call a row makes on the window.
type Call = fn(&MainWindow);

#[test]
fn a_removed_tier_blanks_the_form_and_opens_no_design() {
    on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        let model = w.ui.global::<EditorModel>();
        let remove: Call = |ui| adjust_selection_after_remove(ui, 2);
        let clamp: Call = |ui| clamp_selection_to_tier_count(ui, 3);
        // Selected before, the call, selected after, how far the form's counter rises.
        let rows: [(i32, Call, i32, i32); 7] = [
            (2, remove, -1, 1),
            (3, remove, 2, 0),
            (1, remove, 1, 0),
            (-1, remove, -1, 0),
            (5, clamp, -1, 1),
            (2, clamp, 2, 0),
            (-1, clamp, -1, 0),
        ];
        for (row, (selected, call, after, raised)) in rows.into_iter().enumerate() {
            model.set_selected_tier_index(selected);
            let reset = model.get_form_reset_pulse();
            call(&w.ui);
            assert_eq!(model.get_selected_tier_index(), after, "row {row}");
            assert_eq!(model.get_form_reset_pulse() - reset, raised, "row {row}");
            assert_eq!(model.get_design_opened_pulse(), 0, "row {row}");
        }
    });
}
