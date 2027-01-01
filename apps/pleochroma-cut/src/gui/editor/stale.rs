//! The Retarget staleness badge follows the proposal's basis. A design outside
//! that basis is stale, and an Undo can make it current again.
//!
//! The registry and the badge property are written together: every place that replaces the
//! proposal stamps it.

use crate::{MainWindow, RetargetModel, gui::window_local::window_local};
pub(in crate::gui::editor) use pleochroma_editor::stale::ResultKind;
use pleochroma_editor::{EditorSession, HistoryDesignId, ResultBasis, stale::StaleStamps};
use slint::ComponentHandle;

window_local! {
    /// Holds the basis of each result with a badge.
    static STAMPS: StaleStamps, holds: |_| false;
}

/// Records the basis of a result when it is shown, and badges it against the design `now`.
pub(in crate::gui::editor) fn stamp(
    ui: &MainWindow,
    kind: ResultKind,
    basis: ResultBasis,
    now: &HistoryDesignId,
) {
    STAMPS.with_mut(|stamps| stamps.stamp(kind, basis));
    refresh_badges(ui, now);
}

/// Forgets `kind`'s stamp when its result is discarded, so a badge never outlives its result.
pub(in crate::gui::editor) fn clear(ui: &MainWindow, kind: ResultKind) {
    STAMPS.with_mut(|stamps| stamps.clear(kind));
    ui.global::<RetargetModel>().set_stale(false);
}

/// Carries the stamps that were current over an edit that moved no geometry and no optics.
pub(in crate::gui::editor) fn carry_over(before: &HistoryDesignId, session: &EditorSession) {
    STAMPS.with_mut(|stamps| stamps.carry_over(before, session));
}

/// [`stamp`] without a window.
#[cfg(test)]
pub(in crate::gui::editor) fn stamp_for_test(kind: ResultKind, basis: ResultBasis) {
    STAMPS.with_mut(|stamps| stamps.stamp(kind, basis));
}

/// Whether `kind`'s stamped result is out of date for the design `now`.
#[cfg(test)]
pub(in crate::gui::editor) fn is_stale_for_test(kind: ResultKind, now: &HistoryDesignId) -> bool {
    STAMPS.with(|stamps| stamps.is_stale(kind, now))
}

/// Refreshes the badge against the current design.
pub(in crate::gui::editor) fn refresh_badges(ui: &MainWindow, now: &HistoryDesignId) {
    let stale = STAMPS.with(|stamps| stamps.is_stale(ResultKind::Retarget, now));
    ui.global::<RetargetModel>().set_stale(stale);
}

#[cfg(test)]
mod tests {
    use super::{ResultKind, STAMPS, clear, refresh_badges, stamp};
    use crate::{
        RetargetModel,
        gui::{editor::callbacks::test_window::TestWindow, window_local},
    };
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{HistoryDesignId, ResultBasis};
    use slint::ComponentHandle;

    fn one_tier_design() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::default(),
            vec![ConstraintTier {
                angle_deg: -40.0,
                name: "P1".to_string(),
                indices: vec![0.0, 24.0],
                constraint: MeetConstraint::ScaleReference(0.5),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            }],
        )
    }

    #[test]
    fn the_stamps_go_with_the_window() {
        on_ui_thread(|| {
            let window = TestWindow::on(one_tier_design());
            let ui = &window.ui;
            let kind = ResultKind::Retarget;
            let basis = ResultBasis::of(&window.state.borrow().session);
            let old = window.state.borrow().current_design_id();
            stamp(ui, kind, basis, &old);
            window
                .state
                .borrow_mut()
                .apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(8.0),
                })
                .expect("the edit applies");
            let now = window.state.borrow().current_design_id();
            assert!(STAMPS.peek(|stamps| stamps.is_stale(kind, &now)));

            window_local::release_all();
            assert!(!STAMPS.peek(|stamps| stamps.is_stale(kind, &now)));
        });
    }

    #[test]
    fn a_stamp_lives_until_it_is_replaced_or_cleared() {
        on_ui_thread(|| {
            let window = TestWindow::on(one_tier_design());
            let ui = &window.ui;
            let kind = ResultKind::Retarget;
            let stale = |now: &HistoryDesignId| STAMPS.with(|stamps| stamps.is_stale(kind, now));
            let first = window.state.borrow().current_design_id();
            stamp(ui, kind, ResultBasis::at(first.clone()), &first);
            window
                .state
                .borrow_mut()
                .apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(5.0),
                })
                .expect("the edit applies");
            let second = window.state.borrow().current_design_id();
            stamp(ui, kind, ResultBasis::at(second.clone()), &second);
            assert!(!stale(&second), "the stamp that replaced the first");
            assert!(stale(&first), "one stamp, not two");

            clear(ui, kind);
            assert!(!stale(&first), "no result, no badge");
            window_local::release_all();
        });
    }

    #[test]
    fn the_stale_mark_is_written_with_the_stamp() {
        on_ui_thread(|| {
            let window = TestWindow::on(one_tier_design());
            let ui = &window.ui;
            let model = ui.global::<RetargetModel>();
            let kind = ResultKind::Retarget;
            let basis = ResultBasis::of(&window.state.borrow().session);
            let old = window.state.borrow().current_design_id();

            stamp(ui, kind, basis.clone(), &old);
            assert!(!model.get_stale(), "a result of this moment");

            window
                .state
                .borrow_mut()
                .apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(8.0),
                })
                .expect("the edit applies");
            let new = window.state.borrow().current_design_id();
            refresh_badges(ui, &new);
            assert!(model.get_stale(), "after the edit");

            let of_new = ResultBasis::of(&window.state.borrow().session);
            stamp(ui, kind, of_new.clone(), &new);
            assert!(!model.get_stale(), "the result of the edited design");

            stamp(ui, kind, basis, &new);
            assert!(model.get_stale(), "a result of the design before");

            clear(ui, kind);
            assert!(!model.get_stale(), "cleared");
            refresh_badges(ui, &old);
            assert!(!model.get_stale(), "no later refresh brings it back");

            stamp(ui, kind, of_new, &new);
            window.state.borrow_mut().undo().expect("the edit undoes");
            let undone = window.state.borrow().current_design_id();
            refresh_badges(ui, &undone);
            assert!(model.get_stale(), "after Undo");
            window.state.borrow_mut().redo().expect("the edit redoes");
            let redone = window.state.borrow().current_design_id();
            refresh_badges(ui, &redone);
            assert!(!model.get_stale(), "after Redo");
        });
    }
}
