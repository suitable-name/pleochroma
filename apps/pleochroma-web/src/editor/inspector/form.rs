//! The Tier tab's form: seeding it from the selected tier, the dirty-draft guard, the
//! live critical-angle bar, Remove Relation, and Save / Add Tier.
//!
//! A driven tier's Angle field shows its relation (`=P1 - 2`); Remove Relation keeps the
//! angle and frees the tier.
//!
//! The form's five text / enum fields
//! and the snapshot of what they held when last seeded live in `InspectorModel`, where
//! `form-dirty` is a plain comparison; this module decides WHEN to seed:
//!
//! - a selection change loads the newly selected tier into a clean form, but with a dirty
//!   form only puts up the Keep Draft / Discard Draft choice (`show-dirty-warning`);
//! - after an undo, redo or any edit made elsewhere, a clean form re-seeds from the design
//!   and a dirty one is left alone (forgetting which tier it described when tiers were
//!   added or removed, so a later save cannot land on the wrong row);
//! - a replaced design (New, Open) blanks the form.

use super::{PushCtx, concave, facets, finish, poll::with_current, surface};
use crate::{
    AppWindow, ChipRow, InspectorModel, SolvedInfo,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        state::SolveState,
    },
    editor::edit::{Dirty, set_selection},
    views,
};
use pleochroma_editor::{
    loading::{FormError, non_integral_index_warning},
    session::{EditorSession, relation_removed_text, tier_nudge_label},
    shown_tier_name,
    tier_save::{
        PreparedTierSave, TierFormInput, TierSaveError, plan_tier_save, prepare_tier_form,
        tier_save_error_text_and_field, with_followers,
    },
    view_model::live_margin::form_live_margin,
};
use pleochroma_web_core::{tier_text::TierText, typed_forms::FormState};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::collections::BTreeSet;

/// Blanks the form to its "Add Tier" state (no tier loaded, no draft, no error).
pub(super) fn clear_form(model: &InspectorModel<'_>) {
    model.set_form_error(SharedString::new());
    model.set_form_error_field(SharedString::new());
    model.set_tier_angle("0.0".into());
    model.set_tier_constraint_kind(0);
    model.set_tier_constraint_text(SharedString::new());
    model.set_tier_name(SharedString::new());
    model.set_tier_indices(SharedString::new());
    snapshot_form(model);
    model.set_loaded_tier_index(-1);
    model.set_loaded_relation_note(SharedString::new());
    model.set_show_dirty_warning(false);
    model.set_pending_load_index(-1);
    model.set_angle_margin_level(-1);
    model.set_angle_margin_text(SharedString::new());
    model.set_chips(ModelRc::new(VecModel::<ChipRow>::default()));
    facets::show_annotations(model, None);
    model.set_hides_values(false);
    model.set_solved(SolvedInfo::default());
}

/// Records the fields' current values as the clean baseline `form-dirty` compares with.
fn snapshot_form(model: &InspectorModel<'_>) {
    model.set_loaded_angle(model.get_tier_angle());
    model.set_loaded_constraint_kind(model.get_tier_constraint_kind());
    model.set_loaded_constraint_text(model.get_tier_constraint_text());
    model.set_loaded_name(model.get_tier_name());
    model.set_loaded_indices(model.get_tier_indices());
}

/// Everything blank: no design is loaded.
pub(super) fn clear_all(ui: &AppWindow) {
    let model = ui.global::<InspectorModel>();
    clear_form(&model);
    model.set_schedule_rows(ModelRc::new(VecModel::default()));
    model.set_anchor_hint(false);
    model.set_preform_pending(false);
    model.set_yield_pending(false);
}

/// Seeds the form from tier `idx` and makes it the loaded tier: each field from the row's
/// shared text.
///
/// The Angle field shows a driven tier's relation (`=P1 - 2`), as on the desktop, and
/// otherwise starts from the full-precision angle, so a Save with nothing retyped
/// round-trips bit for bit.
pub(super) fn apply_load(pcx: &PushCtx<'_>, model: &InspectorModel<'_>, idx: usize) {
    let Some(row) = pcx.rows().get(idx) else {
        return;
    };
    model.set_form_error(SharedString::new());
    model.set_form_error_field(SharedString::new());
    model.set_tier_angle(row.angle_seed.as_str().into());
    model.set_tier_constraint_kind(row.constraint_kind);
    model.set_tier_constraint_text(row.constraint_text.as_str().into());
    model.set_tier_name(row.name.as_str().into());
    model.set_tier_indices(row.indices_full.as_str().into());
    snapshot_form(model);
    model.set_loaded_tier_index(i32::try_from(idx).unwrap_or(-1));
    model.set_show_dirty_warning(false);
    model.set_pending_load_index(-1);
    push_live_margin(pcx.design, pcx.n_d, model);
    seed_annotations(pcx, model, idx);
    push_relation_note(pcx, model);
}

/// Loads tier `idx` into the form and publishes its surface finish, for a reload outside the
/// inspector push (the poll's fingerprint does not see a changed loaded tier).
fn load_and_publish(pcx: &PushCtx<'_>, model: &InspectorModel<'_>, idx: usize) {
    apply_load(pcx, model, idx);
    let loaded = usize::try_from(model.get_loaded_tier_index()).ok();
    surface::publish(pcx.ui, pcx.design, loaded);
}

/// Seeds the cheater offset and note fields from tier `idx`.
fn seed_annotations(pcx: &PushCtx<'_>, model: &InspectorModel<'_>, idx: usize) {
    let owner = |saved: String| {
        pcx.design.tier_id_at(idx).map(|tier| TierText {
            epoch: pcx.app.design_epoch,
            tier,
            saved,
        })
    };
    let cheater = owner(
        pcx.design
            .cheater_offset_deg(idx)
            .map_or_else(String::new, |deg| format!("{deg:.2}")),
    );
    let note = owner(
        pcx.design
            .tier_note(idx)
            .map_or_else(String::new, str::to_string),
    );
    facets::show_annotations(model, cheater.zip(note));
}

/// Updates the critical-angle bar for the angle currently in the form: the loaded tier or the
/// named new tier ([`form_live_margin`]).
fn push_live_margin(design: &pleochroma_cut_core::Design, n_d: f64, model: &InspectorModel<'_>) {
    let text = model.get_tier_angle();
    let name = model.get_tier_name();
    let margin = form_live_margin(
        design,
        n_d,
        usize::try_from(model.get_loaded_tier_index()).ok(),
        name.as_str(),
        text.as_str(),
    );
    if let Some(margin) = margin {
        model.set_angle_margin_text(margin.text.into());
        model.set_angle_margin_level(margin.level);
        model.set_angle_margin_is_estimate(margin.is_estimate);
    } else {
        model.set_angle_margin_text(SharedString::new());
        model.set_angle_margin_level(-1);
        model.set_angle_margin_is_estimate(false);
    }
}

/// The guarded entry point for a selection change.
fn on_selection_changed(pcx: &PushCtx<'_>, model: &InspectorModel<'_>, selected: Option<usize>) {
    let loaded = model.get_loaded_tier_index();
    let dirty = model.get_form_dirty();
    match selected {
        Some(idx) => {
            let idx_i = i32::try_from(idx).unwrap_or(-1);
            if dirty && idx_i != loaded {
                model.set_pending_load_index(idx_i);
                model.set_show_dirty_warning(true);
            } else {
                apply_load(pcx, model, idx);
            }
        }
        None => {
            if loaded != -1 {
                if dirty {
                    model.set_pending_load_index(-1);
                    model.set_show_dirty_warning(true);
                } else {
                    clear_form(model);
                }
            }
        }
    }
}

/// After an edit made elsewhere or an undo / redo that left the selection alone.
fn reseed_after_external_change(pcx: &PushCtx<'_>, model: &InspectorModel<'_>) {
    let loaded = model.get_loaded_tier_index();
    let tier_count_changed = pcx.design.tiers.len() != pcx.previous_tiers;
    let in_range = usize::try_from(loaded)
        .ok()
        .filter(|&i| i < pcx.design.tiers.len());
    if model.get_form_dirty() {
        if tier_count_changed {
            // The draft may now describe a different row: forget which tier it was for
            // rather than risk a save landing on the wrong one.
            model.set_loaded_tier_index(-1);
        }
        if let Some(idx) = in_range.filter(|_| !tier_count_changed) {
            seed_annotations(pcx, model, idx);
        }
        return;
    }
    match in_range {
        Some(idx) => apply_load(pcx, model, idx),
        None if loaded >= 0 => clear_form(model),
        None => {}
    }
}

/// One refresh of the Tier tab.
pub(super) fn push(pcx: &PushCtx<'_>) {
    let model = pcx.ui.global::<InspectorModel>();
    if pcx.replaced {
        clear_form(&model);
    }
    let selected = pcx.selected();
    let generation = pcx.design_state.session.current_generation();
    // A concave tier (or a new concave draft) is the subject: no flat selection is not "the
    // flat tier was deselected", so the flat form is left exactly as it is. (The concave
    // form's own push ran first and has already left its mode when it was the one to go.)
    let concave_owns = selected.is_none() && model.get_concave_mode();
    if selected != pcx.previous_selection {
        if !concave_owns {
            on_selection_changed(pcx, &model, selected);
        }
    } else if pcx.previous_generation.is_some_and(|g| g != generation) {
        reseed_after_external_change(pcx, &model);
    }
    push_chips(pcx, &model);
    push_relation_note(pcx, &model);
    model.set_anchor_hint(needs_anchor(pcx));
    // The Surface Finish section shows the tier the form has loaded (the one the Cheater
    // Offset row edits).
    let loaded = usize::try_from(model.get_loaded_tier_index()).ok();
    surface::publish(pcx.ui, pcx.design, loaded);
    // The Pick Meet pill follows the selection at once.
    views::publish_pick_row(pcx.ui, pcx.app);
}

/// Whether the current solve failed for lack of a scale anchor (its "... has no anchor"
/// message), which the Tier tab then explains.
fn needs_anchor(pcx: &PushCtx<'_>) -> bool {
    matches!(
        &pcx.app.solve,
        SolveState::Failed { generation, message }
            if *generation == pcx.design_state.session.current_generation()
                && message.contains("has no anchor")
    )
}

/// The chip row of the loaded tier.
fn push_chips(pcx: &PushCtx<'_>, model: &InspectorModel<'_>) {
    let chips: Vec<ChipRow> = usize::try_from(model.get_loaded_tier_index())
        .ok()
        .and_then(|i| pcx.design.tiers.get(i))
        .map_or_else(Vec::new, |tier| {
            pleochroma_editor::view_model::row_format::index_chip_items(
                &tier.indices,
                &tier.detached,
            )
            .into_iter()
            .map(|chip| ChipRow {
                label: chip.label.into(),
                position: chip.position,
                detached: chip.detached,
            })
            .collect()
        });
    model.set_chips(ModelRc::new(VecModel::from(chips)));
}

/// The relation banner of the loaded tier: its row's `relation_note`, empty when the angle
/// is free or no tier is loaded.
///
/// Read on every push because the note's angle moves with the tier the relation reads.
fn push_relation_note(pcx: &PushCtx<'_>, model: &InspectorModel<'_>) {
    let note = usize::try_from(model.get_loaded_tier_index())
        .ok()
        .and_then(|index| pcx.rows().get(index))
        .map_or("", |row| row.relation_note.as_str());
    model.set_loaded_relation_note(note.into());
}

/// What a successful save reports.
struct Saved {
    /// Where the tier now sits.
    index: usize,
    /// Whether it was added (rather than modified).
    added: bool,
    label: String,
    warning: Option<String>,
    /// Every row the save moved: the saved tier and the tiers following it through a
    /// relation.
    dirty: BTreeSet<usize>,
}

/// A failed save: the message and the field it concerns.
struct SaveError {
    message: String,
    field: &'static str,
}

impl From<FormError> for SaveError {
    fn from(error: FormError) -> Self {
        Self {
            field: error.field.as_str(),
            message: error.message,
        }
    }
}

impl From<TierSaveError> for SaveError {
    fn from(error: TierSaveError) -> Self {
        let (message, field) = tier_save_error_text_and_field(&error);
        Self { message, field }
    }
}

/// The form's fields as the user left them.
struct FormValues {
    index: i32,
    angle: String,
    kind: i32,
    constraint_text: String,
    name: String,
    indices: String,
}

fn read_form(model: &InspectorModel<'_>) -> FormValues {
    FormValues {
        index: model.get_loaded_tier_index(),
        angle: model.get_tier_angle().to_string(),
        kind: model.get_tier_constraint_kind(),
        constraint_text: model.get_tier_constraint_text().to_string(),
        name: model.get_tier_name().to_string(),
        indices: model.get_tier_indices().to_string(),
    }
}

/// Parses the form and applies it as `AddTier` (index < 0) or `ModifyTier`.
///
/// Checks: name collisions, an unresolvable meet name, the tier's carried-through import
/// data and detached set, the auto-name of a new unnamed tier, and (when the Angle field
/// holds `=...`) the tier's relation in the same undo step.
///
/// `Ok(None)`: the form describes the tier as it is, so no edit is made.
fn apply_save(
    session: &mut EditorSession,
    form: &FormValues,
    selected: Option<usize>,
) -> Result<Option<Saved>, SaveError> {
    let design = &session.design;
    let PreparedTierSave {
        tier,
        relation_text,
        target,
    } = prepare_tier_form(
        design,
        TierFormInput {
            index: form.index,
            angle: &form.angle,
            constraint_kind: form.kind,
            constraint_text: &form.constraint_text,
            name: &form.name,
            indices: &form.indices,
        },
    )?;
    let warning = non_integral_index_warning(&tier.indices);
    let Some((index, edit)) = plan_tier_save(
        design,
        form.index,
        tier,
        relation_text.as_deref(),
        target,
        selected,
    )?
    else {
        return Ok(None);
    };
    session.try_apply(edit).map_err(TierSaveError::from)?;
    let label = session
        .design
        .tiers
        .get(index)
        .map_or_default(|_| tier_nudge_label(&session.design, index));
    let dirty = with_followers(&session.design, [index]);
    Ok(Some(Saved {
        index,
        added: form.index < 0,
        label,
        warning,
        dirty,
    }))
}

/// Add Tier / Save Tier (and Enter in a form field). `false`: nothing was saved, and a refusal
/// is on screen.
fn save_tier(ctx: &Ctx) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return false;
    };
    let model = ui.global::<InspectorModel>();
    let form = read_form(&model);
    let outcome = {
        let mut app = ctx.state.borrow_mut();
        let selected = app.selected_tier;
        let Some(design_state) = app.design.as_mut() else {
            return false;
        };
        let outcome = apply_save(&mut design_state.session, &form, selected);
        if let Ok(Some(saved)) = &outcome
            && saved.added
        {
            set_selection(&mut app, Some(saved.index));
        }
        outcome
    };
    match outcome {
        // Nothing to do: the form only reads clean again.
        Ok(None) => {
            model.set_form_error(SharedString::new());
            model.set_form_error_field(SharedString::new());
            snapshot_form(&model);
            true
        }
        Ok(Some(saved)) => {
            model.set_form_error(SharedString::new());
            model.set_form_error_field(SharedString::new());
            // Optimistic: the values were just committed, so the form reads clean against
            // them; the refresh below re-seeds it from the design.
            snapshot_form(&model);
            finish(
                ctx,
                if saved.added {
                    Dirty::All
                } else {
                    Dirty::Tiers(saved.dirty)
                },
            );
            if saved.added {
                show_message(ctx, MessageKind::Info, &format!("Added {}", saved.label));
            }
            // Shown last so it is the one left on screen: worth more attention than the
            // bare confirmation.
            if let Some(warning) = saved.warning {
                show_message(ctx, MessageKind::Info, &warning);
            }
            true
        }
        Err(error) => {
            model.set_form_error(error.message.as_str().into());
            model.set_form_error_field(error.field.into());
            show_message(ctx, MessageKind::Error, &error.message);
            false
        }
    }
}

/// Saves the changed form of a tier that exists. `false`: it was refused, and the reason is on
/// screen.
pub(super) fn settle(ctx: &Ctx) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return true;
    };
    let model = ui.global::<InspectorModel>();
    let form = FormState {
        loaded: model.get_loaded_tier_index(),
        dirty: model.get_form_dirty(),
    };
    if !form.settles() {
        return true;
    }
    // The selection may have moved on: the save re-seeds the form and drops the question.
    let warned = model.get_show_dirty_warning();
    let pending = model.get_pending_load_index();
    if !save_tier(ctx) {
        return false;
    }
    if warned {
        model.set_pending_load_index(pending);
        discard_draft(ctx);
    }
    true
}

/// Asks the Tier tab to put the keyboard cursor in the field named `target` ("angle" or
/// "constraint"): the form focuses it when it shows (or already shows) and clears the
/// request.
pub(super) fn request_focus(model: &InspectorModel<'_>, target: &str) {
    model.set_focus_target(target.into());
    model.set_focus_pending(true);
    model.set_focus_serial(model.get_focus_serial().wrapping_add(1));
}

/// New Tier: blanks the form for a new tier unless a draft would be lost, and puts the
/// cursor in the Angle field.
///
/// From the concave form it first leaves it (an unsaved concave draft raises its own
/// Keep / Discard choice instead and the flat form opens when that is discarded).
pub(super) fn new_tier(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<InspectorModel>();
    if model.get_concave_mode() && !concave::leave_for_new_flat(ctx, &model) {
        return;
    }
    if model.get_form_dirty() && model.get_loaded_tier_index() != -1 {
        model.set_pending_load_index(-1);
        model.set_show_dirty_warning(true);
        return;
    }
    clear_form(&model);
    views::select_tier(ctx, None);
    request_focus(&model, "angle");
}

/// The tier table's "Add Anchor" action.
///
/// It selects tier `index`, opens the Tier tab on it with "Exact scale value" chosen for
/// Meets, and puts the cursor in the scale value field -- the fix the missing-anchor message
/// asks for.
///
/// A draft in the form is never overwritten: the tab then shows its Keep / Discard choice
/// and the cursor stays where it was.
pub fn open_anchor(ctx: &Ctx, index: usize) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<InspectorModel>();
    model.set_tab(0);
    model.set_collapsed(false);
    views::select_tier(ctx, Some(index));
    // The refresh a selection change causes loads the tier into a clean form; run it now
    // (and load explicitly when the tier was already the selected one, which changes
    // nothing for the poll to notice).
    super::refresh(ctx);
    let wanted = i32::try_from(index).unwrap_or(-1);
    if model.get_loaded_tier_index() != wanted && !model.get_form_dirty() {
        with_current(ctx, |pcx| load_and_publish(pcx, &model, index));
    }
    if model.get_loaded_tier_index() != wanted || model.get_form_dirty() {
        return;
    }
    // Set before the snapshot: the form still reads clean, and typing the scale value is
    // what makes it saveable.
    model.set_tier_constraint_kind(2);
    snapshot_form(&model);
    request_focus(&model, "constraint");
}

/// Keep Draft: the form keeps its draft and the warning goes away.
fn keep_draft(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<InspectorModel>();
    model.set_show_dirty_warning(false);
    model.set_pending_load_index(-1);
}

/// Discard Draft: loads the tier the selection moved to (or blanks the form for a new
/// tier).
fn discard_draft(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<InspectorModel>();
    let pending = model.get_pending_load_index();
    model.set_show_dirty_warning(false);
    model.set_pending_load_index(-1);
    match usize::try_from(pending) {
        Ok(idx) => {
            with_current(ctx, |pcx| load_and_publish(pcx, &model, idx));
        }
        Err(_) => clear_form(&model),
    }
}

/// The angle field was edited: refreshes the margin bar.
fn angle_edited(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<InspectorModel>();
    let app = ctx.state.borrow();
    if let Some(design_state) = &app.design {
        let design = &design_state.session.design;
        let n_d = design.effective_refractive_index_with(&app.custom_materials);
        push_live_margin(design, n_d, &model);
    }
}

/// Remove Relation: the loaded tier keeps its angle and stops following the tiers it reads.
fn remove_relation(ctx: &Ctx, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let outcome = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        let name = shown_tier_name(&design_state.session.design, index);
        design_state
            .session
            .clear_tier_relation(index)
            .map(|cleared| cleared.map(|_| name))
    };
    match outcome {
        Ok(Some(name)) => {
            finish(ctx, Dirty::one(index));
            show_message(ctx, MessageKind::Info, &relation_removed_text(&name));
        }
        Ok(None) => {}
        Err(error) => show_message(ctx, MessageKind::Error, &error.to_string()),
    }
}

/// Registers the Tier tab's callbacks.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<InspectorModel>();
    let c = ctx.clone();
    model.on_save_tier(move || {
        let _ = save_tier(&c);
    });
    let c = ctx.clone();
    model.on_new_tier(move || new_tier(&c));
    let c = ctx.clone();
    model.on_keep_draft(move || keep_draft(&c));
    let c = ctx.clone();
    model.on_discard_draft(move || discard_draft(&c));
    let c = ctx.clone();
    model.on_remove_relation(move |index| {
        if crate::editor::settle_typed(&c) {
            remove_relation(&c, index);
        }
    });
    let c = ctx.clone();
    model.on_angle_edited(move || angle_edited(&c));
}
