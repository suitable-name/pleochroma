//! The Gem Material Editor's Refractive Index Curve section: the browser's half of the
//! desktop's Dispersion section.
//!
//! The rules are the editor crate's (`pleochroma_editor::material_editor::dispersion`):
//! `Readout::new` gives the field labels, examples, messages, warnings, readout and curve for
//! the typed coefficient texts, `copy_options` and `copied_texts` fill the fields from a
//! built-in material, `cauchy_seed_texts` starts from the Simple mode's numbers and
//! `coefficients_state` says what the save stores and whether Save is blocked. The mode, the
//! model kind and the six field texts live in the dialog's controls
//! (`MaterialEditorModel.disp-*`); every edit recomputes the readout from them and pushes the
//! view back to the controls. The readout and the curve are cheap, so they run on the page
//! thread.

use std::cell::Cell;

use pleochroma_cut_core::native::dispersion_model_from_json;
use pleochroma_editor::material_editor::{
    MaterialForm,
    dispersion::{
        FIELD_COUNT, KIND_LABELS, ModelKind, Readout, cauchy_seed_texts, coefficients_state,
        copied_texts, copy_options, formula, prefill_for, texts_still_fit,
    },
};
use slint::ComponentHandle;

use super::push;
use crate::{MaterialEditorModel, app::Ctx};

/// The refractive-index slider's range (`OpticsSlider` in `material_editor.slint`).
const RI_RANGE: (f32, f32) = (1.30, 3.20);
/// The dispersion slider's range (`OpticsSlider` in `material_editor.slint`).
const DISPERSION_RANGE: (f32, f32) = (0.0, 0.210);

thread_local! {
    /// The Refractive Index Curve mode the dialog last pushed or handled: 0 Simple, 1
    /// Coefficients. The mode pills write `disp-mode` through a two-way binding before
    /// their callback runs, so the mode a click leaves is remembered here.
    static LAST_MODE: Cell<i32> = const { Cell::new(0) };
}

/// The model kind the model combo names; Cauchy for an index outside the combo.
pub(super) fn kind_of(model: &MaterialEditorModel<'_>) -> ModelKind {
    ModelKind::from_index(model.get_disp_kind()).unwrap_or(ModelKind::Cauchy)
}

/// The coefficient field texts as the controls hold them, in field order.
fn texts_of(model: &MaterialEditorModel<'_>) -> Vec<String> {
    let mut texts = vec![
        model.get_disp_t0().to_string(),
        model.get_disp_t1().to_string(),
        model.get_disp_t2().to_string(),
        model.get_disp_t3().to_string(),
        model.get_disp_t4().to_string(),
        model.get_disp_t5().to_string(),
    ];
    texts.resize(FIELD_COUNT, String::new());
    texts
}

/// Writes `texts` into the coefficient fields, padding with blanks up to [`FIELD_COUNT`].
fn set_texts(model: &MaterialEditorModel<'_>, texts: &[String]) {
    let mut padded = texts.to_vec();
    padded.resize(FIELD_COUNT, String::new());
    let at = |index: usize| padded.get(index).cloned().unwrap_or_default();
    model.set_disp_t0(at(0).into());
    model.set_disp_t1(at(1).into());
    model.set_disp_t2(at(2).into());
    model.set_disp_t3(at(3).into());
    model.set_disp_t4(at(4).into());
    model.set_disp_t5(at(5).into());
}

/// The readout for the model kind and field texts the controls hold.
fn readout_of(model: &MaterialEditorModel<'_>) -> (ModelKind, Readout) {
    let kind = kind_of(model);
    let texts = texts_of(model);
    (kind, Readout::new(kind, &texts))
}

/// The coefficient section's state from the dialog's controls: the dispersion-model JSON to
/// store (`None` in the Simple mode or while a typed model is unusable) and whether that
/// unusable model blocks Save.
pub(super) fn state_of(model: &MaterialEditorModel<'_>) -> (Option<String>, bool) {
    let kind = kind_of(model);
    let texts = texts_of(model);
    coefficients_state(model.get_disp_mode(), kind, &texts)
}

/// `index` and `dispersion` kept inside the Simple-mode sliders' ranges.
const fn within_sliders(index: f32, dispersion: f32) -> (f32, f32) {
    (
        index.clamp(RI_RANGE.0, RI_RANGE.1),
        dispersion.clamp(DISPERSION_RANGE.0, DISPERSION_RANGE.1),
    )
}

/// Pushes `readout` and the texts of `kind` to the dialog's controls.
fn push_view(model: &MaterialEditorModel<'_>, kind: ModelKind, readout: &Readout) {
    model.set_disp_kind_options(push::strings(KIND_LABELS));
    model.set_disp_formula(formula(kind).into());
    model.set_disp_copy_options(push::strings(copy_options(kind)));
    model.set_disp_labels(push::strings(readout.labels.iter().cloned()));
    model.set_disp_placeholders(push::strings(readout.placeholders.iter().cloned()));
    model.set_disp_field_errors(push::strings(readout.field_errors.iter().cloned()));
    model.set_disp_hint(readout.hint.as_str().into());
    model.set_disp_model_error(readout.model_error.as_str().into());
    model.set_disp_warnings(push::strings(readout.warnings.iter().cloned()));
    model.set_disp_valid(readout.valid);
    model.set_disp_n_d(readout.n_d.as_str().into());
    model.set_disp_n_f(readout.n_f.as_str().into());
    model.set_disp_n_c(readout.n_c.as_str().into());
    model.set_disp_delta(readout.delta.as_str().into());
    model.set_disp_abbe(readout.abbe.as_str().into());
    model.set_disp_curve(readout.curve.as_str().into());
    model.set_disp_curve_top(readout.curve_top.as_str().into());
    model.set_disp_curve_bottom(readout.curve_bottom.as_str().into());
}

/// Recomputes the readout from the dialog's controls, pushes the view and, in the
/// Coefficients mode with a usable model, lets the hidden Simple-mode sliders follow the
/// readout's `n_d` and `n_F - n_C` (kept inside their range).
fn refresh_model(model: &MaterialEditorModel<'_>) -> Readout {
    let (kind, readout) = readout_of(model);
    push_view(model, kind, &readout);
    if model.get_disp_mode() == 1 && readout.valid {
        let (index, dispersion) = within_sliders(readout.n_d_value, readout.delta_value);
        model.set_refractive_index(index);
        model.set_dispersion(dispersion);
    }
    readout
}

/// Pushes the section's starting state for the material the dialog will open on: the stored
/// model's own mode, kind and fields (`prefill_for`), or the Simple mode for a material
/// without one. `form` takes what the section holds for the save.
pub(super) fn push_prefill(model: &MaterialEditorModel<'_>, form: &mut MaterialForm) {
    let stored = dispersion_model_from_json(form.dispersion_model_json.trim());
    let prefill = prefill_for(stored.as_ref());
    model.set_disp_mode(prefill.mode);
    LAST_MODE.with(|last| last.set(prefill.mode));
    model.set_disp_kind(prefill.kind);
    set_texts(model, &prefill.texts);
    let readout = refresh_model(model);
    form.dispersion_model_json = state_of(model).0.unwrap_or_default();
    if model.get_disp_mode() == 1 && readout.valid {
        form.refractive_index = model.get_refractive_index();
        form.dispersion = model.get_dispersion();
    }
}

/// Any field edit, model choice or copied material: recompute and push the readout, then
/// refresh the form and the Save checks.
fn recompute(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    refresh_model(&model);
    super::edited(ctx);
}

/// The mode pills: entering Coefficients seeds the fields with the Cauchy fit of the Simple
/// numbers, unless the typed texts still belong to them; leaving copies a usable model's `n_d`
/// and `n_F - n_C` into the Simple sliders and notes the numbers the texts are left with.
fn mode_chosen(ctx: &Ctx, mode: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let was_coefficients = LAST_MODE.with(Cell::get) == 1;
    if mode == 1 && !was_coefficients {
        model.set_disp_mode(1);
        let left = super::take_left(0);
        let now = [model.get_refractive_index(), model.get_dispersion()];
        if !texts_still_fit(&texts_of(&model), &left, &now) {
            model.set_disp_kind(ModelKind::Cauchy.index());
            let seed = cauchy_seed_texts(model.get_refractive_index(), model.get_dispersion());
            set_texts(&model, &seed);
            super::curve_refilled(0, ModelKind::Cauchy);
        }
    } else if mode != 1 {
        if was_coefficients {
            let (_, readout) = readout_of(&model);
            if readout.valid {
                let (index, dispersion) = within_sliders(readout.n_d_value, readout.delta_value);
                model.set_refractive_index(index);
                model.set_dispersion(dispersion);
            }
            super::note_left(
                0,
                vec![model.get_refractive_index(), model.get_dispersion()],
            );
        }
        model.set_disp_mode(0);
    }
    let next = i32::from(mode == 1);
    LAST_MODE.with(|last| last.set(next));
    recompute(ctx);
}

/// Puts the Refractive Index Curve section back into the Simple mode, as a picked template
/// does: the Simple mode stores no coefficient model.
pub(super) fn reset_to_simple(model: &MaterialEditorModel<'_>) {
    model.set_disp_mode(0);
    LAST_MODE.with(|last| last.set(0));
}

/// The model combo picked a kind: each kind keeps its own numbers, so the fields show what
/// this one kept. The kind that is shown already changes nothing.
fn kind_chosen(ctx: &Ctx, kind: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let fields = texts_of(&model);
    model.set_disp_kind(kind);
    if let Some(texts) = super::switch_kind(0, kind_of(&model), &fields) {
        set_texts(&model, &texts);
    }
    recompute(ctx);
}

/// The Copy From combo picked a built-in material: its coefficients fill the fields.
fn copied(ctx: &Ctx, name: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let texts = copied_texts(kind_of(&model), name);
    if texts.is_empty() {
        return;
    }
    set_texts(&model, &texts);
    recompute(ctx);
}

/// Registers the Refractive Index Curve section's callbacks.
pub(super) fn wire(ui: &crate::AppWindow, ctx: &Ctx) {
    let model = ui.global::<MaterialEditorModel>();
    let c = ctx.clone();
    model.on_disp_edited(move || recompute(&c));
    let c = ctx.clone();
    model.on_disp_mode_chosen(move |mode| mode_chosen(&c, mode));
    let c = ctx.clone();
    model.on_disp_kind_chosen(move |kind| kind_chosen(&c, kind));
    let c = ctx.clone();
    model.on_disp_copied(move |name| copied(&c, name.as_str()));
}
