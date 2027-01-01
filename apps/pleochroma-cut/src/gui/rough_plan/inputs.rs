//! The window's plan form and the material list read from the library. The parsing,
//! validation and material rules live in the editor crate.

use super::host::Host;
use crate::{RoughPlanModel, RoughPlannerWindow};
use pleochroma_cut_core::rough_plan::PlanSettings;
use pleochroma_editor::rough_planner::{
    inputs::{FormFields, MaterialChoice, append_custom_materials, built_in_choices, sort_choices},
    problem::FieldProblem,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    rc::Rc,
    sync::{Mutex, PoisonError},
};
use tracing::warn;

/// `ids` sorted and without duplicates.
pub fn sorted_unique(mut ids: Vec<i64>) -> Vec<i64> {
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Reads the plan form off the window (UI thread only).
pub(super) fn read_form(window: &RoughPlannerWindow) -> FormFields {
    let model = window.global::<RoughPlanModel>();
    FormFields {
        kerf_mm: model.get_kerf_mm().to_string(),
        allowance_mm: model.get_allowance_mm().to_string(),
        skin_mm: model.get_skin_mm().to_string(),
        min_width_mm: model.get_min_width_mm().to_string(),
        weighed_ct: model.get_weighed_ct().to_string(),
        max_designs: model.get_max_designs(),
        max_stones: model.get_max_stones(),
        material_index: model.get_material_index(),
    }
}

/// The plan settings, the material's name and the weighed carat as the window's form
/// holds them now (what a run, or a saved plan, is made of besides the model).
///
/// # Errors
///
/// Returns the problem of the first invalid field.
pub(super) fn current_settings(
    host: &Rc<Host>,
) -> Result<(PlanSettings, String, Option<f64>), FieldProblem> {
    let fields = read_form(&host.window);
    let session = host.session.borrow();
    // The carat the window wrote itself is not a weighing.
    pleochroma_editor::rough_planner::inputs::current_settings(
        fields,
        session.carat_shown.as_deref(),
        &session.choices,
    )
}

/// The materials the dialog offers: built-ins with a known specific gravity and catalogue
/// materials with a recorded one, in one alphabetical list. Never a guessed number.
///
/// Waits for the database lock, so it must not run on the UI thread.
pub fn material_choices(db: &Mutex<Database>) -> Vec<MaterialChoice> {
    let mut choices = built_in_choices();
    let rows = db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_custom_materials();
    match rows {
        Ok(rows) => append_custom_materials(
            &mut choices,
            rows.into_iter().map(|row| (row.name, row.specific_gravity)),
        ),
        Err(e) => warn!("Rough planner: could not read the catalog materials: {e}"),
    }
    sort_choices(&mut choices);
    choices
}
