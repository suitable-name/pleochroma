//! The Tier form's commit: parsing, target and name bookkeeping, and the form's own error
//! reporting.

use crate::gui::messages::MessageKind;
use std::{
    cell::{RefCell, RefMut},
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

// The error-field classification and the non-integral-index warning live in
// `pleochroma_editor::loading`, shared with the web inspector. `report_tier_form_error`
// documents the field strings. Re-exported here for `super::tests`.
#[cfg(test)]
pub(super) use pleochroma_editor::loading::tier_form_error_field;
use pleochroma_editor::{
    loading::non_integral_index_warning,
    slider_ranges::{
        AnglePreset, AngleSide, SliderSpecData, TierKind, angle_presets, angle_spec_data,
        format_angle_text, stepped_angle_text,
    },
    tier_save::{
        PreparedTierSave, TierFormInput, TierSaveError, plan_tier_save, prepare_tier_form,
        tier_save_error_text_and_field, with_followers,
    },
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::nudge::tier_nudge_label;
use crate::{
    EditorModel, MainWindow, SliderModel, SliderPreset, SliderSpec,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            guide,
            state::EditorState,
            view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// The label of the tier at `dirty_index`, read while `st` is still borrowed, before the
/// caller drops it.
fn added_tier_label(st: &EditorState, dirty_index: usize) -> Option<String> {
    st.design
        .tiers
        .get(dirty_index)
        .map(|_| tier_nudge_label(&st.design, dirty_index))
}

/// Selects the tier at `dirty_index` and names it in a toast. Setting
/// `EditorModel.selected_tier_index` is enough to reveal it: `editor_view.slint`'s
/// `changed tracked_selected_tier_index` re-seeds the inspector and calls
/// `tier_table.focus_row`, which scrolls the row into view.
fn select_and_announce_added_tier(ui: &MainWindow, dirty_index: usize, label: Option<String>) {
    ui.global::<EditorModel>()
        .set_selected_tier_index(i32::try_from(dirty_index).expect("tier index fits in i32"));
    if let Some(label) = label {
        show_toast(ui, &format!("Added {label}"), MessageKind::Info);
    }
}

/// The table row selected in the inspector; a new tier is inserted right after it.
fn selected_row(ui: &MainWindow) -> Option<usize> {
    usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()).ok()
}

/// The outcome of a successful save, bundled to keep `apply_tier_save_success`'s argument
/// count within clippy's limit.
struct TierSaveOutcome {
    /// The form's own `index` argument: negative for a fresh `AddTier`, the
    /// tier's own index for a `ModifyTier`.
    index: i32,
    /// The saved tier's actual index in `st.design.tiers` after the edit applied.
    dirty_index: usize,
    /// Every row the save changed: the saved tier and the tiers that follow it through
    /// a relation (`relation_ui::with_followers`).
    dirty: BTreeSet<usize>,
    /// [`non_integral_index_warning`]'s verdict for the saved indices, if any.
    non_integral_warning: Option<String>,
}

/// The success arm of [`save_tier_now`]: refreshes the panel and preview, and reveals a new row.
///
/// Clears the form's error and shows the non-integral-index warning (if any). Takes `st` by
/// value so the `AddTier` branch can drop it before [`select_and_announce_added_tier`] calls
/// back into Slint.
fn apply_tier_save_success(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    st: RefMut<'_, EditorState>,
    outcome: TierSaveOutcome,
) {
    let TierSaveOutcome {
        index,
        dirty_index,
        dirty,
        non_integral_warning,
    } = outcome;
    // A successful save means the form is valid again, so this clears whatever the
    // last save's parse/validation error left behind.
    clear_tier_form_error(ui);
    // `AddTier` changes the tier count, so the alignment check falls back to a full solve
    // whatever `dirty` holds; for `ModifyTier` the saved tier and the tiers following it
    // through a relation are exactly what changed.
    refresh_editor_panel_stale(ui, render_ctx, &st, &dirty);
    // The guide's tier steps complete on the saved tier itself (name, angle,
    // indices) -- checked here explicitly as well as inside the stale refresh.
    guide::check_progress(ui, &st);
    submit_preview_replan(
        ui,
        render_ctx,
        preview_state,
        solid_last_solved,
        &st,
        dirty,
        false,
    );
    // Selects and reveals the row just added -- an `AddTier`-only branch, since a
    // `ModifyTier` save is already on the row it edited. See
    // [`select_and_announce_added_tier`]'s own doc comment for why setting
    // `selected_tier_index` alone is enough to reveal it too.
    if index < 0 {
        let label = added_tier_label(&st, dirty_index);
        drop(st);
        select_and_announce_added_tier(ui, dirty_index, label);
    }
    // Shown last so it stays on screen: the toast slot keeps only the latest call, and a
    // possibly unintended fractional index matters more to the cutter than the "Added" toast.
    if let Some(warning) = non_integral_warning {
        show_toast(ui, &warning, MessageKind::Info);
    }
}

/// The handles [`save_tier_now`] needs besides the form itself.
struct SaveServices<'a> {
    state: &'a Rc<RefCell<EditorState>>,
    render_ctx: &'a Arc<Mutex<RenderContext>>,
    preview_state: &'a Arc<SolidPreviewState>,
    solid_last_solved: &'a SolidLastSolved,
}

/// The Tier form's Save action prepares the fields with [`prepare_tier_form`],
/// applies the resulting edit through the session and refreshes the
/// preview and panel on success. A refusal -- a bad field, a relation that cannot hold, a
/// direct angle edit of a tier that follows a relation -- is shown under the field it
/// belongs to ([`report_tier_form_error`]) and changes nothing.
fn save_tier_now(ui: &MainWindow, services: &SaveServices<'_>, form: TierFormInput<'_>) {
    let SaveServices {
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    } = services;
    let index = form.index;
    if !allow_tier_form_commit(ui, state, index) {
        return;
    }
    let prepared = prepare_tier_form(&state.borrow().design, form);
    let PreparedTierSave {
        tier,
        relation_text,
        target,
    } = match prepared {
        Ok(parsed) => parsed,
        Err(e) => {
            report_tier_form_error(ui, &e.message, e.field.as_str());
            return;
        }
    };
    let non_integral_warning = non_integral_index_warning(&tier.indices);
    let mut st = state.borrow_mut();
    // The edit: the tier as the form describes it and, for `=...`, its relation in the same
    // undo step. The session then keeps every relation true and refuses what cannot be.
    let (dirty_index, edit) = match plan_tier_save(
        &st.design,
        index,
        tier,
        relation_text.as_deref(),
        target,
        selected_row(ui),
    ) {
        Ok(Some(planned)) => planned,
        // Fields apply when they are left, so an untouched one hands over the tier as it
        // is: no undo step.
        Ok(None) => {
            drop(st);
            clear_tier_form_error(ui);
            return;
        }
        Err(error) => {
            drop(st);
            let (message, field) = tier_save_error_text_and_field(&error);
            report_tier_form_error(ui, &message, field);
            return;
        }
    };
    let applied = st
        .try_apply(edit)
        .map(|_| dirty_index)
        .map_err(TierSaveError::from);
    match applied {
        Ok(dirty_index) => {
            // Followers (tiers whose angle follows the saved one) moved with it.
            let dirty = with_followers(&st.design, [dirty_index]);
            apply_tier_save_success(
                ui,
                render_ctx,
                preview_state,
                solid_last_solved,
                st,
                TierSaveOutcome {
                    index,
                    dirty_index,
                    dirty,
                    non_integral_warning,
                },
            );
        }
        Err(error) => {
            let (message, field) = tier_save_error_text_and_field(&error);
            report_tier_form_error(ui, &message, field);
        }
    }
}

/// The UI's [`SliderSpec`] for the plain data `pleochroma_editor::slider_ranges` worked out:
/// numbers become `f32`, a missing band becomes an empty one (`band_to <= band_from`).
/// `pub(super)` since the Preform tab's sliders map their data the same way.
pub(super) fn slider_spec_from(data: SliderSpecData) -> SliderSpec {
    use pleochroma::cast::f64_to_f32;
    let (band_from, band_to) = data.band.unwrap_or((0.0, 0.0));
    SliderSpec {
        visible: data.visible,
        usable: data.usable,
        side: data.side.map_or("", AngleSide::name).into(),
        value: f64_to_f32(data.value),
        minimum: f64_to_f32(data.range.min),
        maximum: f64_to_f32(data.range.max),
        step: f64_to_f32(data.range.step),
        fine_step: f64_to_f32(data.range.fine_step),
        mark: f64_to_f32(data.range.mark),
        band_from: f64_to_f32(band_from),
        band_to: f64_to_f32(band_to),
        note: data.note.into(),
        value_text: data.value_text.into(),
    }
}

/// The "Typical" menu's rows for the UI.
fn preset_rows(presets: Vec<AnglePreset>) -> ModelRc<SliderPreset> {
    let rows: Vec<SliderPreset> = presets
        .into_iter()
        .map(|preset| SliderPreset {
            label: preset.label.into(),
            value: pleochroma::cast::f64_to_f32(preset.value_deg),
            value_text: preset.value_text.into(),
            reason: preset.reason.into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// Answers the Tier form's slider (`SliderModel`'s angle callbacks). All four are pure
/// functions of their arguments; the design's refractive index arrives as text, so the
/// answers follow a material change without touching the editor state. The work is done
/// in `pleochroma_editor::slider_ranges`:
///
/// - `angle_spec`: whether the form has a slider, its range, steps, marked band and value;
/// - `angle_presets`: the "Typical" menu;
/// - `angle_text`: the number the slider writes into the Angle field;
/// - `stepped_angle_text`: the field's text after an Up or Down key press (empty when the
///   field holds a calculation or a relation, which the key leaves alone).
///
/// The slider only fills the Angle field in; the form's commit takes the text to the design.
fn setup_angle_slider_callbacks(ui: &MainWindow) {
    let model = ui.global::<SliderModel>();
    model.on_angle_spec(|kind, text, name, ri_text| {
        let n_d = index_from_text(&ri_text);
        let data = TierKind::from_ui_name(&kind).map_or_else(SliderSpecData::default, |kind| {
            angle_spec_data(kind, &text, &name, n_d)
        });
        slider_spec_from(data)
    });
    model.on_angle_presets(|side, ri_text, material| {
        let n_d = index_from_text(&ri_text);
        let presets = AngleSide::from_name(&side)
            .map_or_else(Vec::new, |side| angle_presets(side, n_d, &material));
        preset_rows(presets)
    });
    model.on_angle_text(|value, current| format_angle_text(f64::from(value), &current).into());
    model.on_stepped_angle_text(|current, delta| {
        stepped_angle_text(&current, f64::from(delta))
            .unwrap_or_default()
            .into()
    });
}

/// The design's effective refractive index as the sliders read it from `ri_text`
/// (`EditorModel.effective_ri_text`): `NaN` when the text is not a number, which gives an
/// empty pavilion preset menu and no marked band.
fn index_from_text(ri_text: &str) -> f64 {
    ri_text.trim().parse::<f64>().unwrap_or(f64::NAN)
}

/// The Tier form's Save action: hands the form to [`save_tier_now`], which parses it,
/// applies the resulting edit through the session and refreshes the preview and panel on
/// success.
pub(in crate::gui::editor) fn setup_save_tier_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_tier_form_row(move |identity| {
            if identity.is_empty() {
                return -1;
            }
            weak.upgrade()
                .and_then(|ui| {
                    ui.global::<EditorModel>()
                        .get_tier_form_identities()
                        .iter()
                        .position(|candidate| candidate == identity)
                })
                .and_then(|row| i32::try_from(row).ok())
                .unwrap_or(-1)
        });
    // The concave form's callbacks are wired here, where every argument they need is available.
    super::concave_tier::setup_concave_tier_callbacks(
        ui,
        state,
        render_ctx,
        preview_state,
        solid_last_solved,
    );
    // So are the Angle field's slider callbacks (they need no state at all).
    setup_angle_slider_callbacks(ui);
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_save_tier(
        move |index: i32,
              angle: SharedString,
              constraint_kind: i32,
              constraint_text: SharedString,
              name: SharedString,
              indices: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            save_tier_now(
                &ui,
                &SaveServices {
                    state: &state,
                    render_ctx: &render_ctx,
                    preview_state: &preview_state,
                    solid_last_solved: &solid_last_solved,
                },
                TierFormInput {
                    index,
                    angle: &angle,
                    constraint_kind,
                    constraint_text: &constraint_text,
                    name: &name,
                    indices: &indices,
                },
            );
        },
    );
}

pub(super) fn allow_tier_form_commit(
    ui: &MainWindow,
    state: &RefCell<EditorState>,
    row: i32,
) -> bool {
    if !crate::gui::editor::drain_queued_edits(ui) {
        report_tier_form_error(ui, crate::gui::editor::BUSY_EDIT_TEXT, "");
        return false;
    }
    let model = ui.global::<EditorModel>();
    let revision = model.get_tier_form_commit_revision();
    if model.get_tier_form_conflict_pending() {
        report_tier_form_error(
            ui,
            "Resolve the tier draft warning before applying changes.",
            "",
        );
        return false;
    }
    if revision.is_empty() {
        return true;
    }
    let state = state.borrow();
    let identity = usize::try_from(row)
        .ok()
        .map_or_else(String::new, |row| state.tier_form_identity(row));
    if revision.as_str() == state.current_generation().to_string()
        && identity == model.get_tier_form_commit_identity().as_str()
    {
        return true;
    }
    report_tier_form_error(
        ui,
        "The design changed. Review the draft before applying it.",
        "",
    );
    false
}

/// Clears the inline error state a failed save left behind -- what a successful save of
/// either form (flat or concave) does, so a marker never outlives the failure it reports.
pub(super) fn clear_tier_form_error(ui: &MainWindow) {
    let model = ui.global::<EditorModel>();
    model.set_tier_form_error("".into());
    model.set_tier_form_error_field("".into());
}

/// Shows one tier-form failure inline under its field and as a toast.
///
/// Every failure branch of [`save_tier_now`] goes through here, so the inline message and
/// the toast always agree. `field` is `"angle"`, `"name"`, `"indices"`, `"constraint"`, or
/// `""` for an unclassified error. `editor_inspector.slint` reads it to mark the offending
/// control;
/// see `EditorModel.tier_form_error_field` in `ui/models/editor.slint` for the contract.
pub(super) fn report_tier_form_error(ui: &MainWindow, message: &str, field: &str) {
    let model = ui.global::<EditorModel>();
    model.set_tier_form_error(message.into());
    model.set_tier_form_error_field(field.into());
    show_toast(ui, message, MessageKind::Error);
}

#[cfg(test)]
mod commit_tests;
#[cfg(test)]
mod side_tests;
#[cfg(test)]
mod slider_tests;
