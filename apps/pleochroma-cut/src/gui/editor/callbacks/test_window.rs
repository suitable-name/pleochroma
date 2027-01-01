//! The window of the editor's callback tests: the app's own window with an open design and no
//! event loop.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta};
use pleochroma_editor::EditorSession;
use slint::ComponentHandle;

use crate::{
    EditorModel, MainWindow, TypedDrafts,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{state::EditorState, view::SolidLastSolved},
        solid_preview::preview_state::{NullSink, SolidPreviewState},
    },
};

/// The app's window with an open design and no event loop. Build it inside
/// `pleochroma_cut_ui_units::on_ui_thread`.
pub(in crate::gui::editor) struct TestWindow {
    pub ui: MainWindow,
    pub state: Rc<RefCell<EditorState>>,
    pub render_ctx: Arc<Mutex<RenderContext>>,
    pub preview_state: Arc<SolidPreviewState>,
    pub solid_last_solved: SolidLastSolved,
}

impl TestWindow {
    /// The window with `design` open, at generation 0, with auto-solve off so that no edit
    /// starts a solve. No callback is wired: every settle callback answers "done".
    #[must_use]
    pub fn on(design: Design) -> Self {
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<EditorModel>().set_auto_solve_budget_ms(0);
        let session = EditorSession::with_history(design, History::new());
        Self {
            ui,
            state: Rc::new(RefCell::new(EditorState::fresh_from_session(session))),
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            preview_state: SolidPreviewState::new(Arc::new(NullSink)),
            solid_last_solved: Arc::new(Mutex::new(None)),
        }
    }

    /// Makes the typed-text step answer `code`: `0` done, `1` busy, `2` refused.
    pub fn answer_settle(&self, code: i32) {
        self.ui.global::<TypedDrafts>().on_settle(move || code);
    }

    /// The text and the kind of the newest message.
    #[must_use]
    pub fn message(&self) -> (String, String) {
        (
            self.ui.get_toast_message().to_string(),
            self.ui.get_toast_type().to_string(),
        )
    }

    /// The newest design generation a replan was asked for, 0 for none.
    #[must_use]
    pub fn planned_generation(&self) -> u64 {
        self.preview_state.newest_plan_generation()
    }
}

/// The standard round brilliant: rows 0 to 7 are Table 0, Star 15, Crown Main 34.5, Upper
/// Girdle 41, Girdle 90, Pavilion Main -41, Lower Girdle -42.5 and Culet -0.
#[must_use]
pub(in crate::gui::editor) fn round_brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use pleochroma_cut_core::Edit;
    use pleochroma_cut_ui_units::on_ui_thread;

    use super::*;
    use crate::gui::editor::{BUSY_EDIT_TEXT, drain_pending_edits, view::submit_preview_replan};

    #[test]
    fn a_test_window_holds_an_open_design_and_starts_nothing() {
        on_ui_thread(|| {
            let new_kind = MainWindow::new()
                .expect("the window is built")
                .get_toast_type()
                .to_string();
            let w = TestWindow::on(round_brilliant());
            assert!(w.state.borrow().has_design);
            assert_eq!(w.state.borrow().current_generation(), 0);
            assert_eq!(w.ui.global::<EditorModel>().get_auto_solve_budget_ms(), 0);
            assert_eq!(w.planned_generation(), 0);
            assert_eq!(w.message(), (String::new(), new_kind.clone()));

            assert!(drain_pending_edits(&w.ui));
            w.answer_settle(2);
            assert!(!drain_pending_edits(&w.ui));
            assert_eq!(w.message(), (String::new(), new_kind));
            w.answer_settle(1);
            assert!(!drain_pending_edits(&w.ui));
            assert_eq!(w.message().0, BUSY_EDIT_TEXT);

            w.state
                .borrow_mut()
                .apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(6.0),
                })
                .expect("the width applies");
            let st = w.state.borrow();
            submit_preview_replan(
                &w.ui,
                &w.render_ctx,
                &w.preview_state,
                &w.solid_last_solved,
                &st,
                BTreeSet::new(),
                false,
            );
            assert!(st.current_generation() > 0);
            assert_eq!(w.planned_generation(), st.current_generation());
        });
    }
}
