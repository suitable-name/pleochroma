//! The Stone tab's material row: the Material list, the body color tiles and the RI Override
//! field. Each control has a callback of its own and changes only its own value.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::Edit;
use pleochroma_editor::{
    material::design_material_name_from_index,
    material_pick::{combo_pick_edit, picked_selection, repeats_selection, typed_index_selection},
};
use slint::{ComponentHandle, Model, SharedString};

use super::{end_material_preview, pick_catalog, setup_apply_named_material_callback};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            BUSY_EDIT_TEXT, body_color_combo, drain_pending_edits, guide,
            state::EditorState,
            view::{
                SolidLastSolved, push_material_row, refresh_body_colors,
                refresh_editor_panel_finish_only, submit_preview_replan,
            },
        },
        messages::MessageKind,
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// Which control of the Stone tab's material row was used.
pub(super) enum MaterialRowEdit<'a> {
    /// A row of the Material list.
    Material(i32),
    /// A row of the body color tiles.
    Color(i32),
    /// The text of the RI Override field.
    Index(&'a str),
}

/// The edit `row` makes: only what its control stands for changes. `options` are the rows of the
/// Material list.
///
/// # Errors
///
/// The sentence for a typed index that cannot be read.
pub(super) fn material_row_edit(
    state: &EditorState,
    row: &MaterialRowEdit<'_>,
    options: &[String],
    custom: &[GemMaterial],
) -> Result<Edit, String> {
    let (current, list) = (&state.design.material, &state.body_color_list);
    let material = match *row {
        MaterialRowEdit::Material(index) => {
            let name = design_material_name_from_index(index, options);
            let picked = picked_selection(&state.design, name.as_deref());
            body_color_combo::with_color_row(
                list,
                picked,
                current,
                body_color_combo::own_row(list, current),
            )
        }
        MaterialRowEdit::Color(index) => {
            body_color_combo::with_color_row(list, current.clone(), current, index)
        }
        // While the list asks for a custom index, the index is typed for a design without a
        // material, and a blank text changes nothing.
        MaterialRowEdit::Index(text) => {
            typed_index_selection(&state.design, state.custom_ri_pending(), text)?
                .unwrap_or_else(|| current.clone())
        }
    };
    Ok(combo_pick_edit(&state.design, material, custom))
}

/// Notes what a pick of `row` means for the question "Custom RI...", the last row of `options`.
/// `true`: the pick only asks (or repeats what the design is), so no edit follows. `false`: an
/// ordinary pick; an open question ends.
pub(super) fn note_material_pick(state: &EditorState, row: i32, options: &[String]) -> bool {
    state
        .custom_ri_question
        .note_pick(&state.design, &state.current_design_id(), row, options)
}

/// Applies `row` as one undo step. `Ok(false)`: the design has it already, no step.
///
/// # Errors
///
/// The sentence for a typed index that cannot be read or an edit the design refuses; the design
/// stays as it was.
pub(super) fn apply_row(
    state: &mut EditorState,
    row: &MaterialRowEdit<'_>,
    options: &[String],
    custom: &[GemMaterial],
) -> Result<bool, String> {
    let edit = material_row_edit(state, row, options, custom)?;
    if repeats_selection(&state.design, &edit) {
        return Ok(false);
    }
    state.apply(edit).map_err(|error| error.to_string())?;
    Ok(true)
}

/// What the callbacks of the Stone tab's material row share.
#[derive(Clone)]
struct MaterialRow {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
}

impl MaterialRow {
    /// Applies `row` and refreshes the panel and the preview. The waiting edits are the caller's
    /// to settle first. Shows no message.
    ///
    /// # Errors
    ///
    /// [`BUSY_EDIT_TEXT`] while the design is held, else the sentence of [`apply_row`]; nothing
    /// changes then.
    fn apply(&self, ui: &MainWindow, row: &MaterialRowEdit<'_>) -> Result<(), String> {
        let Ok(mut st) = self.state.try_borrow_mut() else {
            return Err(BUSY_EDIT_TEXT.to_owned());
        };
        let options = shown_options(ui);
        let custom = pick_catalog(&self.render_ctx);
        let before = st.design.material.clone();
        let changed = apply_row(&mut st, row, &options, &custom)?;
        if changed {
            // Before the refresh, whose material sync follows the link.
            if st.design.material != before {
                end_material_preview(ui, &self.render_ctx);
            }
            // A material change never moves a mast: a solved design stays solved.
            refresh_editor_panel_finish_only(ui, &self.render_ctx, &mut st);
        } else {
            // Restore the picker after a withdrawn custom RI question and normalize valid
            // index text even when the value committed is the one already stored.
            match row {
                MaterialRowEdit::Material(_) | MaterialRowEdit::Index(_) => {
                    push_material_row(ui, &st.design, &options, st.custom_ri_pending());
                }
                MaterialRowEdit::Color(_) => refresh_body_colors(ui, &self.render_ctx, &st),
            }
        }
        // A pending Load Selected suggestion describes the material the design had at load
        // time, so an explicit pick clears it.
        ui.global::<EditorModel>()
            .set_material_suggestion_name("".into());
        ui.global::<EditorModel>()
            .set_material_suggestion_text("".into());
        // The guide's "Pick a real material" step completes here.
        guide::check_progress(ui, &st);
        if changed {
            submit_preview_replan(
                ui,
                &self.render_ctx,
                &self.preview_state,
                &self.solid_last_solved,
                &st,
                BTreeSet::new(),
                false,
            );
        }
        Ok(())
    }

    /// A row of the Material list: the last one asks for a custom index, every other one is an
    /// edit.
    fn pick(&self, ui: &MainWindow, row: i32) {
        let Ok(mut st) = self.state.try_borrow_mut() else {
            show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Warning);
            return;
        };
        if note_material_pick(&st, row, &shown_options(ui)) {
            refresh_editor_panel_finish_only(ui, &self.render_ctx, &mut st);
            return;
        }
        drop(st);
        self.tell(ui, &MaterialRowEdit::Material(row));
    }

    /// [`Self::apply`], with the refusal shown as a message.
    fn tell(&self, ui: &MainWindow, row: &MaterialRowEdit<'_>) {
        if let Err(message) = self.apply(ui, row) {
            let kind = if message == BUSY_EDIT_TEXT {
                MessageKind::Warning
            } else {
                MessageKind::Error
            };
            show_toast(ui, &message, kind);
        }
    }
}

/// The Stone tab's material row: `EditorModel.material_picked`, `body_color_picked` and
/// `commit_ri_override`, one callback for each control, each changing only its own value. The
/// option list is the one the cutter saw (`EditorModel.material_combo_options`, pushed on every
/// refresh). Registers `apply_named_material` too.
///
/// While the design has a color pattern its color is the pattern's: the tiles are greyed beside
/// it, so a tile row is not applied.
pub(in crate::gui::editor) fn setup_material_row_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    setup_apply_named_material_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    let row = MaterialRow {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
    };
    let (picked, ui_weak) = (row.clone(), ui.as_weak());
    ui.global::<EditorModel>().on_material_picked(move |index| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if !drain_pending_edits(&ui) {
            return;
        }
        picked.pick(&ui, index);
    });
    setup_custom_ri_dismissed_callback(ui, &row);
    let (colored, ui_weak) = (row.clone(), ui.as_weak());
    ui.global::<EditorModel>()
        .on_body_color_picked(move |index| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !drain_pending_edits(&ui) {
                return;
            }
            colored.tell(&ui, &MaterialRowEdit::Color(index));
        });
    setup_commit_ri_override_callback(ui, &row);
}

/// The rows of the Material list as the cutter saw them.
fn shown_options(ui: &MainWindow) -> Vec<String> {
    ui.global::<EditorModel>()
        .get_material_combo_options()
        .iter()
        .map(|option| option.to_string())
        .collect()
}

/// `EditorModel.custom_ri_dismissed`: Escape in the field of the question. Nothing is applied.
fn setup_custom_ri_dismissed_callback(ui: &MainWindow, row: &MaterialRow) {
    let (row, ui_weak) = (row.clone(), ui.as_weak());
    ui.global::<EditorModel>().on_custom_ri_dismissed(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let Ok(mut st) = row.state.try_borrow_mut() else {
            return;
        };
        st.custom_ri_question.withdraw();
        refresh_editor_panel_finish_only(&ui, &row.render_ctx, &mut st);
    });
}

/// `EditorModel.commit_ri_override`: the commit of the draft `ri-override`.
fn setup_commit_ri_override_callback(ui: &MainWindow, row: &MaterialRow) {
    let (row, ui_weak) = (row.clone(), ui.as_weak());
    ui.global::<EditorModel>()
        .on_commit_ri_override(move |text: SharedString| -> SharedString {
            let Some(ui) = ui_weak.upgrade() else {
                return SharedString::default();
            };
            if !crate::gui::editor::drain_queued_edits(&ui) {
                return BUSY_EDIT_TEXT.into();
            }
            commit_answer(row.apply(&ui, &MaterialRowEdit::Index(&text)))
        });
}

/// The answer of a commit callback: "" for an applied or unchanged value, else the sentence.
fn commit_answer(result: Result<(), String>) -> SharedString {
    result.err().map_or_else(SharedString::default, Into::into)
}
