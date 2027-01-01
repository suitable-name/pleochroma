//! The four steps of the planner's left column and the window's header line.
//!
//! Each step has a done flag, a folded one-line summary and an error line. [`refresh`] rebuilds
//! them after a change of the session, and when the window reports that one of its own values
//! changed (`step_inputs` in `rough_planner_window.slint`). [`build`] is the pure part: it turns
//! the plain [`StepFacts`] into the texts, so the rules are tested without a window.
//!
//! - **Rough** is done when the model is valid: it has a size, evaluates, and no scan is being
//!   read. Its error is the model error.
//! - **Crystal Axis** is done when the axis is known, or when the material has none.
//! - **Shape Cuts** is done when every cut row is valid (no cuts at all is valid).
//! - **Plan Settings** is always done: its fields have defaults.

use super::{
    format::to_i32,
    host::{Host, on_host},
};
use crate::{
    RoughCutRow, RoughFinding, RoughPlanModel,
    gui::model_sync::{push_rows, tracked_rows},
};
use pleochroma_cut_core::{rough_plan::RoughBase, yield_metrics::carat_weight};
use pleochroma_editor::rough_planner::{
    base::is_blank,
    steps::{AxisFact, StepFacts, StepsView, build, shape_of},
};
use slint::{ComponentHandle, SharedString};
use std::rc::Rc;
use tracing::warn;

/// The window's `RoughFinding.level` of a finding that needs no attention (a plain "ok").
const FINDING_OK: i32 = 0;

/// The first error line of the shape cuts, "" for none.
fn first_cut_error(rows: &[RoughCutRow]) -> String {
    rows.iter()
        .map(|row| row.error.to_string())
        .find(|error| !error.is_empty())
        .unwrap_or_default()
}

/// How many lines of the scan's report need attention.
fn open_findings(rows: &[RoughFinding]) -> usize {
    rows.iter()
        .filter(|finding| finding.level > FINDING_OK)
        .count()
}

/// Answers the window's two questions about its lists, refreshes the lines when the window
/// reports a change, and only then lets the window ask.
pub(super) fn wire(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_first_cut_error(|rows| first_cut_error(&tracked_rows(&rows)).into());
    model.on_open_findings(|rows| to_i32(open_findings(&tracked_rows(&rows))));
    model.on_step_inputs_changed(|| on_host(|host| refresh(host)));
    model.set_steps_wired(true);
}

/// Reads the facts off the session and the window. `None` while the session is being written
/// to, which no caller of [`refresh`] may do: nothing asks a second time.
fn collect(host: &Host) -> Option<StepFacts> {
    let model = host.window.global::<RoughPlanModel>();
    let Ok(session) = host.session.try_borrow() else {
        warn!("Rough planner: the step lines were asked for while the session was being changed.");
        return None;
    };
    let base = session.history.model.base;
    let material = usize::try_from(model.get_material_index())
        .ok()
        .and_then(|index| session.choices.get(index));
    let carat = session
        .model_measure
        .as_ref()
        .zip(material)
        .filter(|(_, choice)| choice.specific_gravity > 0.0)
        .map(|(measured, choice)| {
            carat_weight(measured.measure.volume_mm3, choice.specific_gravity)
        });
    let cut_error = first_cut_error(&tracked_rows(&model.get_cuts()));
    let scan_notes = open_findings(&tracked_rows(&model.get_scan_findings()));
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
    Some(StepFacts {
        shape: shape_of(&base),
        extents_mm: base.bounding_box_extents(),
        blank: is_blank(&session.history.model),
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
        cuts: session.history.model.cuts.len(),
        cut_error,
        max_designs: model.get_max_designs(),
        max_stones: model.get_max_stones(),
        use_filter,
        candidate_count: candidate_count.to_string(),
    })
}

/// Writes `view` into the window; what did not change is left alone.
fn push(host: &Host, view: &StepsView) {
    let model = host.window.global::<RoughPlanModel>();
    push_rows(&model.get_step_done(), view.done.to_vec(), |list| {
        model.set_step_done(list);
    });
    let texts = |items: &[String; 4]| -> Vec<SharedString> {
        items.iter().map(|text| text.as_str().into()).collect()
    };
    push_rows(&model.get_step_summary(), texts(&view.summary), |list| {
        model.set_step_summary(list);
    });
    push_rows(&model.get_step_error(), texts(&view.error), |list| {
        model.set_step_error(list);
    });
    if model.get_rough_subtitle().as_str() != view.subtitle {
        model.set_rough_subtitle(view.subtitle.as_str().into());
    }
}

/// Rebuilds the steps and the header line from the session and the window.
pub(super) fn refresh(host: &Host) {
    if let Some(facts) = collect(host) {
        push(host, &build(&facts));
    }
}

#[cfg(test)]
mod tests;
