//! The Slint glue of the Gem Material Editor's Dispersion section.
//!
//! Parsing, model selection, the labels, the formula lines, the live readout and the refusal
//! decisions are the editor crate's (`pleochroma_editor::material_editor::dispersion`), the
//! same ones the browser uses. [`setup_dispersion_callbacks`] hands them to Slint through the
//! pure callbacks of `DispersionEditorModel`, so the dialog keeps no numeric logic of its own.

use crate::{DispersionEditorModel, DispersionView, MainWindow, gui::model_sync::tracked_rows};
use pleochroma_editor::material_editor::dispersion::{
    KIND_LABELS, KindTexts, ModelKind, Prefill, Readout, cauchy_seed_texts, copied_texts,
    copy_options, formula, texts_still_fit,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc};

/// A Slint string model from owned strings.
fn string_model(items: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// The model kind of a combo index; an index outside the combo reads as Cauchy.
fn kind_of(index: i32) -> ModelKind {
    ModelKind::from_index(index).unwrap_or(ModelKind::Cauchy)
}

/// The Slint view of the shared [`Readout`] of the typed fields: what `evaluate` answers.
fn evaluate(kind: i32, texts: &[SharedString]) -> DispersionView {
    let texts: Vec<String> = texts.iter().map(String::from).collect();
    let readout = Readout::new(kind_of(kind), &texts);
    DispersionView {
        valid: readout.valid,
        labels: string_model(readout.labels),
        placeholders: string_model(readout.placeholders),
        field_errors: string_model(readout.field_errors),
        hint: readout.hint.into(),
        model_error: readout.model_error.into(),
        warnings: string_model(readout.warnings),
        n_d: readout.n_d.into(),
        n_f: readout.n_f.into(),
        n_c: readout.n_c.into(),
        delta: readout.delta.into(),
        abbe: readout.abbe.into(),
        n_d_value: readout.n_d_value,
        delta_value: readout.delta_value,
        curve: readout.curve.into(),
        curve_top: readout.curve_top.into(),
        curve_bottom: readout.curve_bottom.into(),
        model_json: readout.model_json.into(),
    }
}

/// The formula line of a combo index.
fn formula_of(kind: i32) -> SharedString {
    formula(kind_of(kind)).into()
}

/// The texts the fields of `curve` show after its model list picked the list index `to`. A negative
/// curve number answers `fields`; an index outside the list reads as Cauchy, as in `evaluate`.
fn switched(kept: &mut KindTexts, curve: i32, to: i32, fields: &[String]) -> Vec<String> {
    usize::try_from(curve).map_or_else(
        |_| fields.to_vec(),
        |curve| kept.switch(curve, kind_of(to), fields),
    )
}

/// The fields of `curve` belong to the list index `kind` now; a negative curve number changes
/// nothing.
fn refilled(kept: &mut KindTexts, curve: i32, kind: i32) {
    if let Ok(curve) = usize::try_from(curve) {
        kept.refilled(curve, kind_of(kind));
    }
}

/// Pushes the model labels and registers the callbacks of `DispersionEditorModel`: the formula
/// line, the live readout for the typed coefficients, the "Copy from" options and their
/// coefficients, the Cauchy starting point for the simple mode's numbers, the rule for showing
/// old texts again, and what the model lists keep for each kind.
pub(super) fn setup_dispersion_callbacks(ui: &MainWindow) {
    let model = ui.global::<DispersionEditorModel>();
    model.set_kind_labels(string_model(KIND_LABELS.map(str::to_owned).to_vec()));
    model.on_formula(formula_of);
    model.on_evaluate(|kind, texts| evaluate(kind, &tracked_rows(&texts)));
    model.on_copy_options(|kind| {
        string_model(ModelKind::from_index(kind).map_or_default(copy_options))
    });
    model.on_coefficient(|kind, name, index| {
        let texts = ModelKind::from_index(kind).map_or_default(|kind| copied_texts(kind, &name));
        usize::try_from(index)
            .ok()
            .and_then(|i| texts.get(i).cloned())
            .unwrap_or_default()
            .into()
    });
    model.on_cauchy_seed(|refractive_index, dispersion, index| {
        let texts = cauchy_seed_texts(refractive_index, dispersion);
        usize::try_from(index)
            .ok()
            .and_then(|i| texts.get(i).cloned())
            .unwrap_or_default()
            .into()
    });
    model.on_texts_still_fit(|texts, left_at, now| {
        let texts: Vec<String> = tracked_rows(&texts)
            .into_iter()
            .map(String::from)
            .collect();
        texts_still_fit(&texts, &tracked_rows(&left_at), &tracked_rows(&now))
    });
    let kept = Rc::new(RefCell::new(KindTexts::default()));
    let store = Rc::clone(&kept);
    model.on_switch_kind(move |curve, to, fields| {
        let fields: Vec<String> = tracked_rows(&fields)
            .into_iter()
            .map(String::from)
            .collect();
        string_model(switched(&mut store.borrow_mut(), curve, to, &fields))
    });
    model.on_curve_refilled(move |curve, kind| refilled(&mut kept.borrow_mut(), curve, kind));
}

/// Pushes the Dispersion section's starting state for the material the editor will open on.
pub(super) fn push_prefill(ui: &MainWindow, prefill: &Prefill) {
    let model = ui.global::<DispersionEditorModel>();
    model.set_prefill_mode(prefill.mode);
    model.set_prefill_kind(prefill.kind);
    model.set_prefill_texts(string_model(prefill.texts.clone()));
}

#[cfg(test)]
mod tests;
