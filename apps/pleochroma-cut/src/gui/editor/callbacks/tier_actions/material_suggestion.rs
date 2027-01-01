//! The catalogue material-suggestion banner's Accept/Dismiss callbacks.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_core::EditError;
use pleochroma_editor::material_pick::material_pick_edit;
use slint::{ComponentHandle, SharedString};

use super::materials_symmetry::end_material_preview;
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            BUSY_EDIT_TEXT, drain_pending_edits, loading,
            state::EditorState,
            view::{SolidLastSolved, refresh_editor_panel_finish_only, submit_preview_replan},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

#[cfg(test)]
mod tests;

/// The edit of the banner's "Set Material": [`loading::material_selection_for_accepted_suggestion`]
/// for `name`, with the look cleanup every material route shares ([`material_pick_edit`]), as
/// one undo step.
fn accept_suggestion(state: &mut EditorState, name: &str) -> Result<(), EditError> {
    let material = loading::material_selection_for_accepted_suggestion(
        name,
        state.design.meta.refractive_index,
        &state.design.material,
    );
    let edit = material_pick_edit(&state.design, material);
    state.apply(edit)
}

/// The material-suggestion banner's "Set Material" action. See `setup_load_selected_callback`
/// for when the banner is shown. Applies [`accept_suggestion`], then clears the banner; a
/// refused accept keeps the offer. The
/// selection pins the schedule's recorded RI as `refractive_index_override` when the suggested
/// built-in's `n_D` would otherwise move it by more than 0.01.
pub(in crate::gui::editor) fn setup_material_suggestion_accept_callback(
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
    ui.global::<EditorModel>()
        .on_material_suggestion_accept(move |name: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !drain_pending_edits(&ui) {
                return;
            }
            let Ok(mut st) = state.try_borrow_mut() else {
                show_toast(&ui, BUSY_EDIT_TEXT, MessageKind::Warning);
                return;
            };
            let before = st.design.material.clone();
            if let Err(e) = accept_suggestion(&mut st, &name) {
                show_toast(&ui, &e.to_string(), MessageKind::Error);
                return;
            }
            // Before the refresh, whose material sync follows the link.
            if st.design.material != before {
                end_material_preview(&ui, &render_ctx);
            }
            refresh_editor_panel_finish_only(&ui, &render_ctx, &mut st);
            // Material-only: geometry is unchanged, only the critical-angle overlay (which
            // depends on n_D) needs a fresh render.
            submit_preview_replan(
                &ui,
                &render_ctx,
                &preview_state,
                &solid_last_solved,
                &st,
                BTreeSet::new(),
                false,
            );
            drop(st);
            ui.global::<EditorModel>()
                .set_material_suggestion_name("".into());
            ui.global::<EditorModel>()
                .set_material_suggestion_text("".into());
        });
}

/// The banner's dismiss ("No thanks") action. It only clears the banner; the schedule's material
/// and RI stay as loaded.
pub(in crate::gui::editor) fn setup_material_suggestion_dismiss_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_material_suggestion_dismiss(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            ui.global::<EditorModel>()
                .set_material_suggestion_name("".into());
            ui.global::<EditorModel>()
                .set_material_suggestion_text("".into());
        });
}
