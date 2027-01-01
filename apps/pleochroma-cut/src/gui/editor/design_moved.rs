//! Tells the windows that follow the open design when it has become another one.
//!
//! Every refresh of the editor calls [`note`]. When the design's identity differs from the one
//! announced last, [`announce`] runs in the next event-loop turn, with no borrow held. A window
//! that must follow the design adds one line there; none polls the generation on a timer. A
//! listener may be called twice for one design, so it is safe to repeat.

use super::{
    callbacks::{look_at_held_row, tier_builder_design_moved},
    cutting_mode, explore, raw_text, render_color, ri_range, state::EditorState, stone_pattern,
    stone_preview, sweep, trials,
};
use crate::{EditorModel, MainWindow, VariantsModel};
use pleochroma_editor::HistoryDesignId;
use slint::ComponentHandle;
use std::cell::RefCell;

/// Posts [`announce`] when the design of `state` has not been announced yet.
pub(in crate::gui::editor) fn note(ui: &MainWindow, state: &EditorState) {
    let now = state.current_design_id();
    // Asked before `moved` stores the new identity.
    let another_document = is_another_document(state.announced_design.borrow().as_ref(), &now);
    let Some(design) = moved(&state.announced_design, now) else {
        return;
    };
    // Refused only when the event loop has ended: nobody is left to tell.
    let _ = ui
        .as_weak()
        .upgrade_in_event_loop(move |ui| announce(&ui, &design, another_document));
}

/// Whether `now` belongs to another document than the last announced design.
fn is_another_document(previous: Option<&HistoryDesignId>, now: &HistoryDesignId) -> bool {
    previous.is_none_or(|previous| !previous.same_document(now))
}

/// `now` when it differs from the design held in `announced`, which then holds it.
fn moved(
    announced: &RefCell<Option<HistoryDesignId>>,
    now: HistoryDesignId,
) -> Option<HistoryDesignId> {
    let mut held = announced.borrow_mut();
    if held.as_ref() == Some(&now) {
        return None;
    }
    *held = Some(now.clone());
    Some(now)
}

/// Tells every listener that the open design is `design` now. `another_document` also raises
/// `EditorModel.design_opened_pulse`.
pub(in crate::gui::editor) fn announce(
    ui: &MainWindow,
    design: &HistoryDesignId,
    another_document: bool,
) {
    stone_preview::design_moved(ui, design);
    tier_builder_design_moved(ui);
    stone_pattern::design_moved(ui);
    render_color::design_moved(ui, design);
    crate::gui::editor::compare::follow_design(ui, design);
    if another_document {
        let model = ui.global::<EditorModel>();
        model.set_design_opened_pulse(model.get_design_opened_pulse().wrapping_add(1));
    }
    cutting_mode::design_moved(ui);
    // An edit whose solve does not start (Auto-Solve off) passes no other place of the RI range.
    ri_range::field::standing_changed(ui);
    sweep::design_moved(ui, design);
    trials::design_moved(ui, design);
    explore::design_moved(ui, design);
    raw_text::design_moved(ui, design);
    ui.global::<VariantsModel>().invoke_design_moved();
    look_at_held_row(ui);
    crate::gui::material_reference::design_changed();
    ui.global::<EditorModel>().invoke_angle_live_preview();
}

#[cfg(test)]
mod tests {
    use super::super::callbacks::test_window::{TestWindow, round_brilliant};
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
    use pleochroma_editor::EditorSession;

    #[test]
    fn only_another_document_counts_as_opened() {
        let mut session = EditorSession::fresh();
        let first = session.current_design_id();
        let another = |now: &HistoryDesignId| is_another_document(Some(&first), now);
        assert!(is_another_document(None, &first));

        session
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the width applies");
        assert!(!another(&session.current_design_id()), "after an edit");
        session.undo().expect("the edit can be undone");
        assert!(!another(&session.current_design_id()), "after Undo");
        session.redo().expect("the edit can be redone");
        assert!(!another(&session.current_design_id()), "after Redo");

        assert!(another(&EditorSession::fresh().current_design_id()));
        session.replace_with(EditorSession::fresh());
        assert!(another(&session.current_design_id()));
    }

    #[test]
    fn the_open_signal_is_raised_once_for_another_document_only() {
        on_ui_thread(|| {
            let w = TestWindow::on(round_brilliant());
            let model = w.ui.global::<EditorModel>();
            let id = w.state.borrow().current_design_id();

            announce(&w.ui, &id, false);
            assert_eq!(model.get_design_opened_pulse(), 0);
            announce(&w.ui, &id, true);
            assert_eq!(model.get_design_opened_pulse(), 1);
            model.set_design_opened_pulse(i32::MAX);
            announce(&w.ui, &id, true);
            assert_eq!(model.get_design_opened_pulse(), i32::MIN);
            assert_eq!(model.get_form_reset_pulse(), 0);
        });
    }

    #[test]
    fn the_model_tells_an_opened_design_from_a_blanked_form() {
        on_ui_thread(|| {
            let w = TestWindow::on(round_brilliant());
            let model = w.ui.global::<EditorModel>();
            let opened = Calls::<()>::default();
            let sink = opened.sink();
            model.on_stone_design_opened(move || sink(()));
            pump(0);

            model.set_form_reset_pulse(1);
            pump(0);
            assert_eq!(opened.take().len(), 0, "a blanked form opens no design");
            model.set_design_opened_pulse(1);
            pump(0);
            assert_eq!(opened.take().len(), 1);
        });
    }

    #[test]
    fn the_design_is_announced_once_per_change() {
        let mut state = EditorState::fresh();
        let asked = |state: &EditorState| {
            moved(&state.announced_design, state.current_design_id()).is_some()
        };
        assert!(asked(&state));
        assert!(!asked(&state));
        state
            .apply(Edit::AddTier {
                index: 0,
                tier: ConstraintTier {
                    angle_deg: 0.0,
                    name: "T".to_string(),
                    indices: vec![],
                    constraint: MeetConstraint::ScaleReference(0.32),
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                },
            })
            .expect("a tier can be added");
        assert!(asked(&state), "after an edit");
        assert!(state.undo().expect("the edit can be undone").is_some());
        assert!(asked(&state), "the old design again is a change");
        state.replace_wholesale(EditorState::fresh());
        assert!(asked(&state), "another document");
        assert!(!asked(&state));
    }
}
