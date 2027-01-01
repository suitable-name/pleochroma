//! The browser Rough Planner's Save flow: the Save name row, the `.psrd` text built with
//! `pleochroma_web_core::planner_save`, and the `rough_plans` store.
//!
//! A save writes the results as they stand on screen: the rough, settings, material and
//! weighed carat the layouts were planned for, the layouts with the cutter's re-fit and
//! hand-turn edits applied, and the Crystal Axis rules and stone choices as they stand (the
//! stone poses the cutter chose stay stone choices in the saved sections, as the desktop
//! keeps them), with the rules the plan was planned with beside them when the cutter changed
//! them since. An opened saved plan keeps the shapes its file recorded, and a fresh plan
//! records the shapes its designs had when it was planned, so a design rescaled since is
//! not re-measured into it. The rough color of an opened plan goes into the save.
//!
//! A save under a free name adds a plan. A save under a taken name asks first and then
//! replaces exactly one plan of that name (the opened one when it has the name, else the
//! newest), and only when the plans of the name are still those the question spoke of (see
//! `replace`).

mod replace;

pub(in crate::planner) use replace::{PendingSave, drop_pending};

use super::{
    super::{axis, with_state},
    ShownPlan,
};
use crate::{RoughPlanModel, app::Ctx, library};
use pleochroma_cut_core::rough_plan::{
    RoughLayout,
    measure::DesignMeasure,
    orientation::PlanSettingsOverrides,
    saved::{
        format::{CarriedSections, SerializeInput},
        hull_base::frame_dto,
        naming::{clean_plan_name, default_plan_name},
    },
};
use pleochroma_editor::rough_planner::saved_texts::{NO_LAYOUTS_TO_SAVE, save_refusal};
use pleochroma_web_core::{
    planner_library::{design_records, library_stamp_id},
    planner_save::{ranked_for_save, serialize_saved_plan},
};
use slint::ComponentHandle;
use std::collections::BTreeMap;

/// The browser's clock as Unix seconds for saved plans: `Date.now()` in milliseconds, floored
/// to whole seconds (`0` when the clock is before the epoch).
fn now_unix_secs() -> i64 {
    let ms = crate::platform::epoch_ms();
    if ms > 0.0 {
        pleochroma::cast::f64_to_i64((ms / 1000.0).floor())
    } else {
        0
    }
}

/// `RoughPlanModel.begin_save`: opens the name row with the default plan name and marks
/// whether the save takes the starred layouts only.
pub(super) fn begin_save(ctx: &Ctx, selected_only: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    if model.get_running() {
        model.set_error_text("Wait for the plan to finish before saving.".into());
        return;
    }
    // A field still being typed is applied first; an invalid one says why.
    if let Err(message) = super::super::settle::settle_inputs(ctx) {
        model.set_error_text(message.into());
        return;
    }
    let name = with_state(|state| {
        let plan = state
            .shown
            .as_ref()
            .filter(|plan| !plan.layouts.is_empty())?;
        Some(default_plan_name(
            &plan.model,
            &plan.material_name,
            crate::platform::wall_seconds(now_unix_secs()),
        ))
    });
    let Some(name) = name else {
        model.set_error_text(NO_LAYOUTS_TO_SAVE.into());
        return;
    };
    model.set_error_text("".into());
    model.set_save_name(name.into());
    with_state(|state| drop_pending(&ui, state));
    model.set_results_tab(0);
    model.set_save_selected_only(selected_only);
    model.set_save_name_open(true);
}

/// `RoughPlanModel.confirm_save`: saves the chosen layouts under the name in the name row. A
/// taken name is asked about first; the name row stays open behind the question.
pub(super) fn confirm_save(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    if let Err(message) = super::super::settle::settle_inputs(ctx) {
        model.set_error_text(message.into());
        return;
    }
    if model.get_confirm_overwrite_open() {
        return;
    }
    let name = clean_plan_name(model.get_save_name().as_str());
    if name.is_empty() {
        model.set_error_text("Enter a name for the saved plan.".into());
        return;
    }
    let selected_only = model.get_save_selected_only();
    let prepared = with_state(|state| {
        let plan = state.shown.as_ref()?;
        // The layouts on screen with the cutter's re-fit and hand-turn edits, and the
        // Crystal Axis rules and stone choices as they stand.
        let layouts = axis::layouts_with_edits(state);
        // A plan opened from the store keeps the library its design ids came from.
        let opened = state.loaded.as_ref().map(|loaded| loaded.library_id);
        let color = plan.carried.colour.clone();
        let payload = save_payload(
            plan,
            &layouts,
            &state.history.overrides,
            &name,
            selected_only,
            state.measures.all(),
            opened.unwrap_or_else(|| {
                super::super::saved::library_identity()
                    .or_else(|| library_stamp_id(&library::listing().0))
            }),
        );
        Some((state.save_ticket(), color, payload))
    });
    let Some((ticket, color, prepared)) = prepared else {
        model.set_error_text(NO_LAYOUTS_TO_SAVE.into());
        return;
    };
    let prepared = match prepared {
        Ok(prepared) => prepared,
        Err(message) => {
            model.set_error_text(message.into());
            return;
        }
    };
    model.set_error_text("".into());
    let pending = PendingSave::new(prepared, name, color, ticket);
    with_state(|state| state.pending_save = Some(pending));
    replace::ask(ctx);
}

/// `RoughPlanModel.confirm_overwrite`: Replace stores the save that was asked about, Cancel
/// drops it and leaves the name row open.
pub(super) fn confirm_overwrite(ctx: &Ctx, replace: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if replace {
        replace::store(ctx);
    } else {
        with_state(|state| drop_pending(&ui, state));
    }
}

/// The `.psrd` text of a save with what the page needs to know of it.
struct Prepared {
    /// The text to store.
    payload: String,
    /// How many layouts the text holds.
    count: usize,
    /// How many layouts the plan had.
    all_rows: usize,
    /// The creation time the text states, Unix seconds.
    created_at: i64,
}

/// What the save carries over from the shown plan: the color, and the color wizard's choices
/// of the stones that are still as the plan holds them. A stone the cutter re-fitted or
/// turned by hand is another stone than the one the wizard chose a pose for.
fn carried_for(plan: &ShownPlan, layouts: &[RoughLayout]) -> CarriedSections {
    let mut carried = plan.carried.clone();
    carried.wizard_pose_choices.retain(|choice| {
        let (Ok(layout), Ok(stone)) = (
            usize::try_from(choice.layout),
            usize::try_from(choice.stone),
        ) else {
            return false;
        };
        let stone_in = |list: &[RoughLayout]| {
            list.get(layout)
                .and_then(|layout| layout.stones.get(stone))
                .copied()
        };
        let now = stone_in(layouts);
        now.is_some() && now == stone_in(&plan.layouts)
    });
    carried
}

/// Builds the `.psrd` text of `plan` as saved under `name`.
///
/// The layouts `rows_to_save` picks from `layouts` (the layouts on screen with the cutter's
/// re-fit and hand-turn edits applied), with the design records and their shapes (the plan's
/// recorded shapes for an opened plan, else the measured shapes in `measures`), the Crystal
/// Axis `overrides` as they stand and `plan.overrides`, the rules the plan was planned
/// with, recorded as `[axis.planned]` when they differ.
fn save_payload(
    plan: &ShownPlan,
    layouts: &[RoughLayout],
    overrides: &PlanSettingsOverrides,
    name: &str,
    selected_only: bool,
    measures: &BTreeMap<i64, DesignMeasure>,
    library_id: Option<u32>,
) -> Result<Prepared, String> {
    if let Some(refusal) = save_refusal(layouts.len(), &plan.keep, selected_only) {
        return Err(refusal.to_string());
    }
    let ranked = ranked_for_save(layouts, &plan.keep, selected_only);
    let count = ranked.len();
    let designs = design_records(&ranked, &plan.titles, &plan.shapes, measures);
    let created_at = now_unix_secs();
    let payload = serialize_saved_plan(
        &SerializeInput {
            name,
            created_at,
            library_id,
            model: &plan.model,
            material_name: &plan.material_name,
            weighed_ct: plan.weighed_ct,
            settings: &plan.settings,
            candidate_source: plan.candidate_source,
            designs: &designs,
            layouts: &ranked,
        },
        overrides,
        Some(&plan.overrides),
        plan.source_frame.map(frame_dto),
        &carried_for(plan, layouts),
    )?;
    Ok(Prepared {
        payload,
        count,
        all_rows: layouts.len(),
        created_at,
    })
}
