//! The critical-angle margin bar under the Tier form's Angle field, behind
//! `EditorModel.angle_live_preview` (`ui/models/editor.slint`).

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_editor::view_model::live_margin::form_live_margin;
use slint::{ComponentHandle, SharedString};

use crate::{
    EditorModel, MainWindow, TierDraft, bridge::render_thread::RenderContext,
    gui::editor::state::EditorState,
};

/// Answers `EditorModel.angle_live_preview`: the global `TierDraft` asks when the form changes,
/// and `design_moved` when the design does.
pub(in crate::gui::editor) fn setup_angle_live_preview_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_angle_live_preview(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        refresh(&ui, &state, &render_ctx);
    });
}

/// Shows the margin bar for what the Tier form holds now.
///
/// The bar itself is [`form_live_margin`], shared with the web inspector: the same functions a
/// saved row's margin mark uses, so a value typed but not yet saved reads the identical bar. The
/// text may be a number, arithmetic (`41.5+0.3`) or a relation (`=P1-2`, read as the angle it
/// would give). It uses the same custom-material-aware
/// [`pleochroma_cut_core::Design::effective_refractive_index_with`] as the tier rows' margin
/// cells, so a saved row and the bar never differ by the index. Text that is not an angle, a
/// zero angle, or a crown angle with no pavilion tier in the design to estimate against,
/// clears the bar (`level = -1`). While the editor state is busy the bar stays as it is: the
/// edit that holds the state ends in `design_moved`, which asks again.
fn refresh(ui: &MainWindow, state: &RefCell<EditorState>, render_ctx: &Mutex<RenderContext>) {
    let draft = ui.global::<TierDraft>();
    let loaded = usize::try_from(draft.get_loaded_tier_index()).ok();
    let name = draft.get_tier_name();
    let text = draft.get_tier_angle();
    let margin = {
        let Ok(st) = state.try_borrow() else {
            return;
        };
        let catalog = RenderContext::custom_catalog(render_ctx);
        let n_d = st.design.effective_refractive_index_with(&catalog);
        form_live_margin(&st.design, n_d, loaded, &name, &text)
    };
    let model = ui.global::<EditorModel>();
    if let Some(bar) = margin {
        model.set_angle_live_margin_text(bar.text.into());
        model.set_angle_live_margin_level(bar.level);
        model.set_angle_live_margin_is_estimate(bar.is_estimate);
    } else {
        model.set_angle_live_margin_text(SharedString::new());
        model.set_angle_live_margin_level(-1);
        model.set_angle_live_margin_is_estimate(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::EditorSession;

    /// P1 at -43 (pavilion) and C1 at 34.5 (crown).
    fn session() -> EditorSession {
        let mut session = EditorSession::fresh();
        for (index, (name, angle)) in [("P1", -43.0), ("C1", 34.5)].into_iter().enumerate() {
            let tier = ConstraintTier {
                angle_deg: angle,
                name: name.to_owned(),
                indices: vec![0.0, 24.0],
                constraint: MeetConstraint::ScaleReference(0.65),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            };
            session
                .apply(Edit::AddTier { index, tier })
                .expect("a tier is added");
        }
        session
    }

    #[test]
    fn the_bar_reads_the_form_where_it_lives() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let state = RefCell::new(EditorState::fresh_from_session(session()));
            let ctx = Mutex::new(RenderContext::default());
            let draft = ui.global::<TierDraft>();
            let model = ui.global::<EditorModel>();
            let n_d = state.borrow().design.effective_refractive_index();
            let shown = || {
                (
                    model.get_angle_live_margin_text(),
                    model.get_angle_live_margin_level(),
                    model.get_angle_live_margin_is_estimate(),
                )
            };

            draft.set_loaded_tier_index(0);
            draft.set_tier_angle("41.5+0.3".into());
            refresh(&ui, &state, &ctx);
            assert!(!model.get_angle_live_margin_is_estimate());
            assert_eq!(
                model.get_angle_live_margin_text().to_string(),
                format!(
                    "{:+.1}\u{b0}",
                    pleochroma_cut_core::tier_margin_deg(41.8, n_d)
                )
            );

            draft.set_loaded_tier_index(1);
            refresh(&ui, &state, &ctx);
            assert!(model.get_angle_live_margin_is_estimate());

            draft.set_loaded_tier_index(-1);
            draft.set_tier_name("P9".into());
            refresh(&ui, &state, &ctx);
            assert!(!model.get_angle_live_margin_is_estimate());
            draft.set_tier_name(SharedString::new());
            refresh(&ui, &state, &ctx);
            assert!(model.get_angle_live_margin_is_estimate());

            draft.set_tier_angle("abc".into());
            refresh(&ui, &state, &ctx);
            assert_eq!(shown(), (SharedString::new(), -1, false));

            draft.set_tier_angle("41.5".into());
            refresh(&ui, &state, &ctx);
            let before = shown();
            let held = state.borrow_mut();
            draft.set_tier_angle("20".into());
            refresh(&ui, &state, &ctx);
            drop(held);
            assert_eq!(shown(), before);
        });
    }
}
