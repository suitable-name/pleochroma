//! The Gem Material Editor's Per-Axis Curves section: the browser's half of the desktop's
//! `MaterialAxisCurves` section (`ui/components/material_editor/axis_curves.slint`).
//!
//! The rules are the editor crate's (`pleochroma_editor::material_editor::curves`):
//! `CurvesForm` holds the Simple | Curves mode, the model kind of each curve and its
//! coefficient texts; `resolve` checks the curve a material's optical character needs;
//! `seeded` fills a new curve from the dialog's numbers; `readout_line` is the readout under
//! the fields. The state lives in the dialog's controls (`PerAxisCurvesModel`: the mode, both
//! curves' kinds, the twelve field texts and the view of the shown curve); every edit
//! recomputes the view from the controls and pushes it back. The view is cheap, so it runs on
//! the page thread.

use std::cell::Cell;

use pleochroma::optics::materials::OpticalCharacter;
use pleochroma_editor::material_editor::{
    LibraryMaterialRecord, MaterialForm,
    curves::{
        BIAXIAL_NOTE, CURVE_FOR_LABELS, CURVES, CurvesForm, EXTRAORDINARY_RAY, readout_line, seeded,
    },
    dispersion::{FIELD_COUNT, KIND_LABELS, ModelKind, Readout, texts_still_fit},
    is_biaxial, optical_character_from_index,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::push;
use crate::{MaterialEditorModel, PerAxisCurvesModel, app::Ctx};

thread_local! {
    /// The Per-Axis Curves mode the dialog last pushed or handled: 0 Simple, 1 Curves. The mode
    /// pills write `PerAxisCurvesModel.mode` through a two-way binding before their callback
    /// runs, so the mode a click leaves is remembered here.
    static LAST_MODE: Cell<i32> = const { Cell::new(0) };
}

/// The optics character at an optical-character combo index; isotropic for an index outside
/// the combo.
fn character_of(character_index: i32) -> OpticalCharacter {
    optical_character_from_index(character_index).unwrap_or(OpticalCharacter::Isotropic)
}

/// The model-combo index of each curve, as the controls hold it.
fn kinds_of(model: &PerAxisCurvesModel<'_>) -> [i32; CURVES] {
    let mut kinds = [ModelKind::Cauchy.index(); CURVES];
    for (slot, value) in kinds.iter_mut().zip(model.get_kinds().iter()) {
        *slot = value;
    }
    kinds
}

/// The model kind of each curve as the controls hold it; Cauchy for an index outside the list.
pub(super) fn shown_kinds(model: &PerAxisCurvesModel<'_>) -> [ModelKind; CURVES] {
    kinds_of(model).map(|kind| ModelKind::from_index(kind).unwrap_or(ModelKind::Cauchy))
}

/// The coefficient field texts of one curve, as the controls hold them.
fn curve_texts_of(model: &PerAxisCurvesModel<'_>, curve: usize) -> Vec<String> {
    let texts: Vec<String> = model.get_texts().iter().map(String::from).collect();
    (0..FIELD_COUNT)
        .map(|i| {
            texts
                .get(curve * FIELD_COUNT + i)
                .cloned()
                .unwrap_or_default()
        })
        .collect()
}

/// The curve the editor shows: 0 for a uniaxial material, the "Curve For" choice for a biaxial
/// one.
fn shown_curve(model: &PerAxisCurvesModel<'_>, character_index: i32) -> usize {
    usize::from(is_biaxial(character_of(character_index)) && model.get_curve_for() == 1)
}

/// The section as the controls hold it (what the dialog's Save stores).
pub(super) fn read_form(model: &PerAxisCurvesModel<'_>) -> CurvesForm {
    let kinds = kinds_of(model);
    let texts: Vec<String> = model.get_texts().iter().map(String::from).collect();
    CurvesForm::from_raw(model.get_mode(), &kinds, &texts)
}

/// Pushes `form` into the section's controls: the mode, each curve's model kind and its
/// [`FIELD_COUNT`] field texts (curve 0 first).
fn push_state(model: &PerAxisCurvesModel<'_>, form: &CurvesForm) {
    model.set_mode(i32::from(form.on));
    model.set_kinds(ModelRc::new(VecModel::from(form.kinds.to_vec())));
    let texts: Vec<SharedString> = form
        .texts
        .iter()
        .flat_map(|curve| {
            curve
                .iter()
                .cloned()
                .chain(std::iter::repeat(String::new()))
                .take(FIELD_COUNT)
        })
        .map(SharedString::from)
        .collect();
    model.set_texts(ModelRc::new(VecModel::from(texts)));
}

/// Pushes the view of the shown curve from the controls: the coefficient field labels,
/// examples and errors, the hint, the model error, the warnings, the readout line and whether
/// both curves a biaxial material needs are usable.
fn push_view(model: &PerAxisCurvesModel<'_>, character_index: i32) {
    let curve = shown_curve(model, character_index);
    let curve_kinds = kinds_of(model);
    let kind_index = curve_kinds[curve];
    let kind = ModelKind::from_index(kind_index).unwrap_or(ModelKind::Cauchy);
    let texts = curve_texts_of(model, curve);
    let readout = Readout::new(kind, &texts);
    model.set_labels(push::strings(readout.labels.iter().cloned()));
    model.set_placeholders(push::strings(readout.placeholders.iter().cloned()));
    model.set_field_errors(push::strings(readout.field_errors.iter().cloned()));
    model.set_hint(readout.hint.as_str().into());
    model.set_model_error(readout.model_error.as_str().into());
    model.set_warnings(push::strings(readout.warnings.iter().cloned()));
    model.set_valid(readout.valid);
    model.set_readout(readout_line(kind_index, &texts).into());
    let usable = |slot: usize| {
        let slot_kind = ModelKind::from_index(curve_kinds[slot]).unwrap_or(ModelKind::Cauchy);
        Readout::new(slot_kind, &curve_texts_of(model, slot)).valid
    };
    model.set_usable(usable(0) && usable(1));
}

/// Recomputes the view of the shown curve and pushes it.
pub(super) fn refresh(model: &PerAxisCurvesModel<'_>, character_index: i32) {
    push_view(model, character_index);
}

/// Pushes the section's starting state for the material the dialog opens on: the stored
/// curves (`CurvesForm::from_stored`) in Curves mode when the record has them, the Simple mode
/// otherwise, with "Curve For" back on the alpha ray. The form keeps the stored curves until
/// the section is edited (`curves_keep`).
pub(super) fn push_prefill(
    curves: &PerAxisCurvesModel<'_>,
    editor: &MaterialEditorModel<'_>,
    stored: Option<&LibraryMaterialRecord>,
) {
    let curves_form = CurvesForm::from_stored(
        stored.and_then(|record| record.per_axis_dispersion_json.as_deref()),
    );
    push_state(curves, &curves_form);
    curves.set_curve_for(0);
    LAST_MODE.with(|last| last.set(i32::from(curves_form.on)));
    push_view(curves, editor.get_optical_character_index());
}

/// The plain numbers a new curve is seeded from ([`seeded`]); the last one tells a two-axis
/// material.
fn numbers_of(form: &MaterialForm) -> [f32; 5] {
    let biaxial = is_biaxial(character_of(form.optical_character_index));
    [
        form.refractive_index,
        form.dispersion,
        form.birefringence,
        form.biaxial_delta_beta_alpha,
        f32::from(u8::from(biaxial)),
    ]
}

/// Seeds each curve whose texts do not belong to the numbers of the dialog with the Cauchy fit
/// of `form`'s numbers: curve 0 always, curve 1 when the material is biaxial. `left_at` are the
/// numbers the typed texts were left with. `filled` takes each seeded curve: a save counts a
/// curve as changed against what filled its fields. Answers which curves were seeded.
fn seed_unfit_curves(
    curves: &PerAxisCurvesModel<'_>,
    form: &MaterialForm,
    left_at: &[f32],
    filled: &mut CurvesForm,
) -> [bool; CURVES] {
    let mut seeded_curves = [false; CURVES];
    let seed = seeded(form);
    let mut kinds = kinds_of(curves);
    let mut texts: Vec<String> = curves.get_texts().iter().map(String::from).collect();
    texts.resize(CURVES * FIELD_COUNT, String::new());
    let biaxial = is_biaxial(character_of(form.optical_character_index));
    for (slot, slot_kind) in kinds.iter_mut().enumerate() {
        let typed = &texts[slot * FIELD_COUNT..(slot + 1) * FIELD_COUNT];
        if (slot == 1 && !biaxial) || texts_still_fit(typed, left_at, &numbers_of(form)) {
            continue;
        }
        seeded_curves[slot] = true;
        *slot_kind = seed.kinds[slot];
        filled.kinds[slot] = seed.kinds[slot];
        filled.texts[slot].clone_from(&seed.texts[slot]);
        for (target, source) in texts[slot * FIELD_COUNT..(slot + 1) * FIELD_COUNT]
            .iter_mut()
            .zip(&seed.texts[slot])
        {
            target.clone_from(source);
        }
    }
    curves.set_kinds(ModelRc::new(VecModel::from(kinds.to_vec())));
    let shared: Vec<SharedString> = texts.into_iter().map(SharedString::from).collect();
    curves.set_texts(ModelRc::new(VecModel::from(shared)));
    seeded_curves
}

/// The stored form with the numbers the dialog's controls hold now, `None` while the dialog is
/// closed.
fn form_now(editor: &MaterialEditorModel<'_>) -> Option<MaterialForm> {
    let mut form = super::with_form(Clone::clone)?;
    form.refractive_index = editor.get_refractive_index();
    form.dispersion = editor.get_dispersion();
    form.birefringence = editor.get_birefringence();
    form.biaxial_delta_beta_alpha = editor.get_biaxial_delta();
    form.optical_character_index = editor.get_optical_character_index();
    Some(form)
}

/// The mode pills: entering Curves seeds each curve whose texts do not belong to the numbers of
/// the dialog with their Cauchy fit ([`seeded`]); leaving keeps the typed curves, notes the
/// numbers they are left with and stores none (the Simple mode stores no curve).
fn mode_chosen(ctx: &Ctx, mode: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let editor = ui.global::<MaterialEditorModel>();
    let curves = ui.global::<PerAxisCurvesModel>();
    let was_curves = LAST_MODE.with(Cell::get) == 1;
    if mode == 1 && !was_curves {
        curves.set_mode(1);
        if let Some(form) = form_now(&editor) {
            // `update_form` holds the open dialog while its closure runs, so the dialog is
            // asked before it and told after it.
            let left = super::take_left(1);
            let mut seeded_curves = [false; CURVES];
            super::update_form(|open| {
                seeded_curves = seed_unfit_curves(&curves, &form, &left, &mut open.curves_filled);
            });
            let kinds = shown_kinds(&curves);
            for (slot, seeded_now) in seeded_curves.into_iter().enumerate() {
                if seeded_now {
                    super::curve_refilled(slot + 1, kinds[slot]);
                }
            }
        }
    } else if mode != 1 {
        if was_curves && let Some(form) = form_now(&editor) {
            super::note_left(1, numbers_of(&form).to_vec());
        }
        curves.set_mode(0);
    }
    LAST_MODE.with(|last| last.set(i32::from(mode == 1)));
    super::edited(ctx);
}

/// The biaxial "Curve For" combo picked the alpha or the gamma ray: show that curve's view.
fn curve_for_chosen(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let editor = ui.global::<MaterialEditorModel>();
    let curves = ui.global::<PerAxisCurvesModel>();
    curves.set_curve_for(index);
    push_view(&curves, editor.get_optical_character_index());
}

/// The model combo of the shown curve picked a kind: each kind keeps its own numbers, so that
/// curve's fields show what this one kept.
fn kind_chosen(ctx: &Ctx, chosen_kind: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let editor = ui.global::<MaterialEditorModel>();
    let curves = ui.global::<PerAxisCurvesModel>();
    let slot = shown_curve(&curves, editor.get_optical_character_index());
    let fields = curve_texts_of(&curves, slot);
    let mut kinds = kinds_of(&curves);
    kinds[slot] = chosen_kind;
    curves.set_kinds(ModelRc::new(VecModel::from(kinds.to_vec())));
    let to = ModelKind::from_index(chosen_kind).unwrap_or(ModelKind::Cauchy);
    if let Some(kept) = super::switch_kind(slot + 1, to, &fields) {
        let mut texts: Vec<SharedString> = curves.get_texts().iter().collect();
        texts.resize(CURVES * FIELD_COUNT, SharedString::default());
        for (entry, text) in texts[slot * FIELD_COUNT..(slot + 1) * FIELD_COUNT]
            .iter_mut()
            .zip(kept)
        {
            *entry = text.into();
        }
        curves.set_texts(ModelRc::new(VecModel::from(texts)));
    }
    super::edited(ctx);
}

/// Puts the Per-Axis Curves section back into the Simple mode, as a picked template does: the
/// Simple mode stores no curve.
pub(super) fn reset_to_simple(model: &PerAxisCurvesModel<'_>) {
    model.set_mode(0);
    LAST_MODE.with(|last| last.set(0));
}

/// Registers the Per-Axis Curves section's labels and callbacks.
pub(super) fn wire(ui: &crate::AppWindow, ctx: &Ctx) {
    let model = ui.global::<PerAxisCurvesModel>();
    model.set_kind_options(push::strings(KIND_LABELS));
    model.set_curve_for_options(push::strings(CURVE_FOR_LABELS));
    model.set_extraordinary_ray(EXTRAORDINARY_RAY.into());
    model.set_biaxial_note(BIAXIAL_NOTE.into());
    let c = ctx.clone();
    model.on_mode_chosen(move |mode| mode_chosen(&c, mode));
    let c = ctx.clone();
    model.on_curve_for_chosen(move |index| curve_for_chosen(&c, index));
    let c = ctx.clone();
    model.on_kind_chosen(move |kind| kind_chosen(&c, kind));
    let c = ctx.clone();
    model.on_edited(move || super::edited(&c));
}
