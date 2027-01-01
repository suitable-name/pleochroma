//! The four steps of the planner's left column and the header line on the browser screen.
//!
//! The rules are `pleochroma_editor::rough_planner::steps::build`: this module only collects the
//! facts it reads from the planner's state and the model, and writes the result into
//! `RoughPlanModel`'s step lists and subtitle. A list is set only when it differs, so an
//! unchanged step is no change for the screen.

use super::with_state;
use crate::{AppWindow, RoughPlanModel};
use pleochroma_cut_core::{rough_plan::RoughBase, yield_metrics::carat_weight};
use pleochroma_editor::rough_planner::{
    base::is_blank,
    steps::{AxisFact, StepFacts, StepsView, build, shape_of},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

/// The window's `RoughFinding.level` of a finding that needs no attention (a plain "ok").
const FINDING_OK: i32 = 0;

/// Reads the step facts off the planner's state and the model. The model error line is the
/// window's own `model-error`, which the Rough card's edits and readout fill.
fn collect(model: &RoughPlanModel<'_>) -> StepFacts {
    with_state(|state| {
        let rough = &state.history.model;
        let base = rough.base;
        let material = usize::try_from(model.get_material_index())
            .ok()
            .and_then(|index| state.choices.get(index));
        let carat = state
            .shape
            .measure()
            .zip(material)
            .filter(|(_, choice)| choice.specific_gravity > 0.0)
            .map(|(measured, choice)| carat_weight(measured.volume_mm3, choice.specific_gravity));
        let rows = model.get_cuts();
        let cut_error = (0..rows.row_count())
            .filter_map(|index| rows.row_data(index))
            .map(|row| row.error.to_string())
            .find(|error| !error.is_empty())
            .unwrap_or_default();
        let findings = model.get_scan_findings();
        let scan_notes = (0..findings.row_count())
            .filter_map(|index| findings.row_data(index))
            .filter(|finding| finding.level > FINDING_OK)
            .count();
        let axis_error = if model.get_axis_note_level() == 3 {
            model.get_axis_note().to_string()
        } else {
            String::new()
        };
        let scan = matches!(base, RoughBase::Hull { .. });
        let axis = if !model.get_axis_available() {
            AxisFact::NotApplicable
        } else if model.get_axis_set() {
            AxisFact::Set(model.get_axis_sentence().to_string())
        } else {
            AxisFact::Unknown
        };
        let use_filter = model.get_use_filter();
        let candidate_count = if use_filter {
            model.get_filter_count_text()
        } else {
            model.get_library_count_text()
        };
        StepFacts {
            shape: shape_of(&base),
            extents_mm: base.bounding_box_extents(),
            blank: is_blank(rough),
            material: material.map_or_default(|choice| choice.name.clone()),
            carat,
            model_error: model.get_model_error().to_string(),
            reading: if model.get_mesh_busy() {
                model.get_mesh_busy_text().to_string()
            } else {
                String::new()
            },
            scan_file: if scan {
                model.get_scan_file().to_string()
            } else {
                String::new()
            },
            scan_notes: if scan { scan_notes } else { 0 },
            axis,
            axis_error,
            cuts: rough.cuts.len(),
            cut_error,
            max_designs: model.get_max_designs(),
            max_stones: model.get_max_stones(),
            use_filter,
            candidate_count: candidate_count.to_string(),
        }
    })
}

/// Sets a list property to `wanted` unless it already holds exactly that, so an unchanged
/// list is no change for the screen.
fn set_list<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    wanted: &[T],
    set: impl FnOnce(ModelRc<T>),
) {
    let same = current.row_count() == wanted.len()
        && wanted
            .iter()
            .enumerate()
            .all(|(index, item)| current.row_data(index).as_ref() == Some(item));
    if !same {
        set(ModelRc::new(VecModel::from(wanted.to_vec())));
    }
}

/// Writes `view` into the model; what did not change is left alone.
fn push(ui: &AppWindow, view: &StepsView) {
    let model = ui.global::<RoughPlanModel>();
    set_list(&model.get_step_done(), &view.done, |list| {
        model.set_step_done(list);
    });
    let texts = |items: &[String; 4]| -> Vec<SharedString> {
        items.iter().map(|text| text.as_str().into()).collect()
    };
    set_list(&model.get_step_summary(), &texts(&view.summary), |list| {
        model.set_step_summary(list);
    });
    set_list(&model.get_step_error(), &texts(&view.error), |list| {
        model.set_step_error(list);
    });
    if model.get_rough_subtitle().as_str() != view.subtitle {
        model.set_rough_subtitle(view.subtitle.as_str().into());
    }
}

/// Rebuilds the steps and the header line from the planner's state and the model.
pub(super) fn push_steps(ui: &AppWindow) {
    let model = ui.global::<RoughPlanModel>();
    let facts = collect(&model);
    push(ui, &build(&facts));
}
