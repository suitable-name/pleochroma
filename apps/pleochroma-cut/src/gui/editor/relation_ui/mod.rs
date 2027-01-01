//! Tier relations in the desktop editor: a tier's angle that FOLLOWS other tiers
//! (`P2 = P1 - 2`), typed into the Tier form's Angle field with a leading `=`.
//!
//! The engine and the session API live in `pleochroma_editor::session` (relations are
//! kept true through every edit, undo and redo, and a direct edit of a driven angle is
//! refused). This group is the desktop's side of it:
//!
//! - this file -- the few callbacks that have no other home (`RelationModel`: "Remove
//!   relation", the hint of an angle cell that cannot be edited), the split of nudge targets
//!   into driven and free tiers, and the refresh that includes a tier's followers.
//!
//! Callers elsewhere in the editor: the Tier form's Save (`tier_form.rs`), the inline angle
//! cell, keyboard and wheel nudges (`nudge.rs`), delete (`tier_crud.rs`), the linked step
//! series (`tier_generation.rs`) and the angle drag handle (`manipulate/`).

pub(in crate::gui::editor) use pleochroma_editor::tier_save::with_followers;

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_core::Design;
use pleochroma_editor::{
    session::{DRIVEN_ANGLE_HINT, relation_cleared_text, relation_removed_text},
    shown_tier_name,
};
use slint::ComponentHandle;

use super::{
    state::EditorState,
    view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
};
use crate::{
    MainWindow, RelationModel,
    bridge::render_thread::RenderContext,
    gui::{show_toast, solid_preview::preview_state::SolidPreviewState},
};

/// Splits `targets` into the tiers whose angle follows a relation (they take no direct
/// angle edit) and the free ones, each in the given order.
pub(in crate::gui::editor) fn split_driven_targets(
    design: &Design,
    targets: &[usize],
) -> (Vec<usize>, Vec<usize>) {
    targets
        .iter()
        .copied()
        .partition(|&tier| design.is_tier_driven(tier))
}

/// [`refresh_editor_panel_stale`] and the preview replan for an edit of the tiers in
/// `dirty`, widened to every tier that follows one of them: the rows a relation moved
/// along with the edited tier are as stale as the edited tier itself.
pub(in crate::gui::editor) fn refresh_with_followers(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    st: &EditorState,
    dirty: impl IntoIterator<Item = usize>,
) {
    let dirty = with_followers(&st.design, dirty);
    refresh_editor_panel_stale(ui, render_ctx, st, &dirty);
    submit_preview_replan(
        ui,
        render_ctx,
        preview_state,
        solid_last_solved,
        st,
        dirty,
        false,
    );
}

/// The sentence for the relations the last edits freed because a tier they read was
/// removed (taking the session's notice), if any -- for the end of a delete toast.
pub(in crate::gui::editor) fn take_cleared_relations_sentence(
    st: &mut EditorState,
) -> Option<String> {
    st.take_relation_notice()
        .as_ref()
        .and_then(relation_cleared_text)
}

/// Registers `RelationModel`'s callbacks: "Remove relation" in the Tier form and the hint
/// for an angle cell that cannot be edited. (The linked step series registers beside the
/// plain one, in `tier_generation.rs`.)
pub(in crate::gui::editor) fn setup_relation_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<RelationModel>()
        .on_remove_relation(move |index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            // The name as the tier table shows it, taken before the relation is cleared.
            let label = shown_tier_name(&st.design, index);
            match st.clear_tier_relation(index) {
                Ok(None) => {}
                Ok(Some(_)) => {
                    // The angle did not move, but the row's link badge and the form's
                    // Angle field change.
                    refresh_with_followers(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        [index],
                    );
                    drop(st);
                    show_toast(&ui, &relation_removed_text(&label), MessageKind::Info);
                }
                Err(error) => {
                    drop(st);
                    show_toast(&ui, &error.to_string(), MessageKind::Error);
                }
            }
        });
    let ui_weak = ui.as_weak();
    ui.global::<RelationModel>()
        .on_explain_driven_angle(move || {
            if let Some(ui) = ui_weak.upgrade() {
                show_toast(&ui, DRIVEN_ANGLE_HINT, MessageKind::Info);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::editor::{BUSY_EDIT_TEXT, callbacks::test_window::TestWindow};
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit, History, PreformSpec, ScheduleMeta};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::EditorSession;

    fn tier(name: &str, angle_deg: f64) -> ConstraintTier {
        ConstraintTier {
            angle_deg,
            name: name.to_owned(),
            indices: vec![0.0, 24.0],
            constraint: MeetConstraint::ScaleReference(0.65),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    }

    /// P1 at -41 and P2 at -39 (pavilion), C1 at 34.5 (crown), none following anything.
    fn session() -> EditorSession {
        let mut session = EditorSession::fresh();
        for (index, (name, angle)) in [("P1", -41.0), ("P2", -39.0), ("C1", 34.5)]
            .into_iter()
            .enumerate()
        {
            session
                .apply(Edit::AddTier {
                    index,
                    tier: tier(name, angle),
                })
                .expect("a tier is added");
        }
        session
    }

    #[test]
    fn nudge_targets_split_into_driven_and_free() {
        let mut session = session();
        session.set_tier_relation(1, "=P1 - 2").unwrap();
        let (driven, free) = split_driven_targets(&session.design, &[0, 1, 2]);
        assert_eq!(driven, vec![1]);
        assert_eq!(free, vec![0, 2]);
        let (driven, free) = split_driven_targets(&session.design, &[]);
        assert!(driven.is_empty() && free.is_empty());
    }

    /// A window on three crown tiers, C2 following C1, with the relation callbacks wired.
    fn wired() -> TestWindow {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            vec![tier("C1", 40.0), tier("C2", 38.0), tier("C3", 30.0)],
        );
        let w = TestWindow::on(design);
        setup_relation_callbacks(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        w.state
            .borrow_mut()
            .set_tier_relation(1, "C1 - 5")
            .expect("the relation holds");
        w
    }

    /// Removes the relation of tier `index` through the callback, from an empty toast.
    fn remove(w: &TestWindow, index: i32) {
        crate::gui::messages::dismiss_test_window(&w.ui);
        w.ui.global::<RelationModel>().invoke_remove_relation(index);
    }

    #[test]
    fn a_free_tier_is_freed_only_after_the_waiting_nudge() {
        on_ui_thread(|| {
            let w = wired();
            for index in [-1, 2, 99] {
                remove(&w, index);
                assert!(w.state.borrow().is_driven(1), "index {index}");
                assert_eq!(w.message().0, "", "index {index}");
            }

            w.answer_settle(1);
            remove(&w, 1);
            assert!(w.state.borrow().is_driven(1));
            assert_eq!(w.message().0, BUSY_EDIT_TEXT);

            w.answer_settle(0);
            remove(&w, 1);
            assert!(!w.state.borrow().is_driven(1));
            assert_eq!(
                w.message(),
                (relation_removed_text("C2"), "info".to_owned())
            );

            // A relation that stays gives no facet angle, so freeing C2 is refused.
            let expected = {
                let mut state = w.state.borrow_mut();
                state
                    .set_tier_relation(1, "C1 - 8")
                    .expect("the relation holds");
                state
                    .set_tier_relation(2, "C1 - 5")
                    .expect("the relation holds");
                state.design.tiers[0].angle_deg = 5.0;
                EditorSession::with_history(state.design.clone(), History::new())
                    .clear_tier_relation(1)
                    .expect_err("the other relation gives no facet angle")
                    .to_string()
            };
            remove(&w, 1);
            assert!(w.state.borrow().is_driven(1));
            assert!(w.state.borrow().is_driven(2));
            assert_eq!(w.message(), (expected, "error".to_owned()));
        });
    }
}
